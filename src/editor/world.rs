use crate::util::{HashMap, HashSet};

use anyhow::Ok;
use fastnbt::LongArray;
use log::info;

use crate::{generator::{build_claim::BuildClaim, buildings::BuildingData, districts::{Parcel, ParcelAnalysis, ParcelID, ParcelType, District, DistrictID}, nbts::StructureID}, geometry::{Cardinal, DOWN, Point2D, Point3D, Rect2D, Rect3D}, http_mod::{GDMCHTTPProvider, HeightMapType}, minecraft::{Biome, Block, BlockID, Chunk, util::point_to_chunk_coordinates}};

use super::{terrain_snapshot::TerrainSnapshot, Editor};

const CHUNK_SIZE : i32 = 16;

/// Checked access into a `map[x][z]` 2D grid by a `Point2D`.
///
/// Returns `None` for any out-of-bounds coordinate — crucially including
/// *negative* ones, which a bare `point.x as usize` cast would otherwise wrap
/// into a huge index and panic on. This is the single choke point that makes
/// the World maps impossible to panic-index. Callers that sample a cell or two
/// past the build edge (road bands, search frontiers) get `None` and decide
/// what to do, rather than crashing the generator.
fn cell_2d<T>(map: &[Vec<T>], point: Point2D) -> Option<&T> {
    if point.x < 0 || point.y < 0 {
        log_oob(point);
        return None;
    }
    match map.get(point.x as usize).and_then(|col| col.get(point.y as usize)) {
        Some(cell) => Some(cell),
        None => {
            log_oob(point);
            None
        }
    }
}

/// Trace (not warn) on out-of-bounds map access. OOB is *expected* here —
/// `is_water` / road-band / search-frontier probes routinely sample a cell or
/// two past the build edge, so a louder level would flood every normal run and
/// bury the signal. At `RUST_LOG=trace` this leaves a coordinate trail so a
/// genuine bug (a wrong point that silently gets skipped instead of panicking)
/// can still be tracked down.
fn log_oob(point: Point2D) {
    log::trace!("World map access out of bounds at {:?}; returning None", point);
}

/// How far [`World::water_distance`] measures; anything farther reads as this.
pub const WATER_DISTANCE_CAP: u16 = 64;

#[derive(Debug)]
pub struct World {
    pub build_area : Rect3D,
    pub parcels : HashMap<ParcelID, Parcel>,
    pub parcel_analysis_data : HashMap<ParcelID, ParcelAnalysis>,
    pub district_analysis_data : HashMap<DistrictID, ParcelAnalysis>,
    pub districts : HashMap<DistrictID, District>,
    pub parcel_map : Vec<Vec<Option<ParcelID>>>,
    pub district_map : Vec<Vec<Option<DistrictID>>>,
    pub buildings : Vec<BuildingData>,
    /// The next free building id; every building takes one from
    /// [`World::new_building_id`], so no two share an id.
    pub next_building_id : usize,
    pub structures : Vec<StructureID>,
    /// Per wall gate: the centre of its opening (at the passage floor) and the
    /// direction of the passage through it, pointing into town where the gate
    /// builder could tell (always, for the standard wall's wide gates).
    pub gate_locations : Vec<(Point3D, Cardinal)>,
    /// Per wall gate, the cells its civic banners hang in and the way each faces
    /// (along the passage, one pair outward and one inward), recorded by the gate
    /// builder from the gatehouse's own geometry so each banner sits on a jamb.
    /// Hung by `generator/civic_banner.rs`.
    pub gate_banner_mounts : Vec<(Point3D, Cardinal)>,
    /// Walkway guard posts grouped by wall tower: each inner Vec holds the
    /// walkable feet positions (walkway cell at surface + 1) just outside one
    /// tower's base, where a guard NPC can stand. Populated by `build_wall_towers`.
    pub tower_guard_posts : Vec<Vec<Point3D>>,
    /// Per wall tower: `(base_centre, support_y)` — the tower's 5×5 base centre
    /// (build-area local) and a height within its solid base ring. Used to hang
    /// the civic banner on the tower's outward face without reading blocks back
    /// (see `generator/civic_banner.rs`). Populated by `build_wall_towers`.
    pub tower_bases : Vec<(Point2D, i32)>,
    /// Per placed structure instance (keyed by `StructureID::id`): the
    /// hand-authored worker stand posts transformed into world coords —
    /// `(feet_position, yaw_degrees)`. Populated at placement from the
    /// structure's `anchors` (NBT-local stand/look cells); consumed by the
    /// settlement worker pass so a building's crew stands at its declared
    /// interior spots instead of the auto-discovered cells outside.
    pub structure_anchors : HashMap<u32, Vec<(Point3D, f32)>>,
    /// Regularized "inside the wall" cell set. When `Some`, `get_urban_points`
    /// returns it instead of the raw district union (see districts/footprint.rs).
    pub urban_footprint : Option<HashSet<Point2D>>,
    /// Distance (in blocks, 4-neighbour steps) from each column to the nearest
    /// water column, capped at [`WATER_DISTANCE_CAP`]; built on first use from
    /// the terrain at that time (`is_water`); reset when water is drained
    /// (`set_drained_surface`). See [`World::water_distance`].
    water_distance: std::cell::OnceCell<Vec<Vec<u16>>>,

    ground_height_map : Vec<Vec<i32>>,
    ground_block_map : Vec<Vec<Block>>,
    ocean_floor_height_map : Vec<Vec<i32>>,
    ground_biome_map: Vec<Vec<Biome>>,
    motion_blocking_height_map : Vec<Vec<i32>>,
    build_claim_map : Vec<Vec<BuildClaim>>,
    pub chunks: HashMap<Point2D, Chunk>,
    /// Absolute Y band a terrain fixture kept chunk sections for. Outside it
    /// `get_block` synthesises air above and stone below instead of `None`,
    /// so a fixture world reads like the live one. `None` for live/synthetic.
    pub trimmed_y_range: Option<(i32, i32)>,
}

impl World {
    pub async fn new(provider: &GDMCHTTPProvider) -> anyhow::Result<Self> {
        let build_area = provider.get_build_area().await.expect("Failed to get build area");
        let (origin_x, origin_z, size_x, size_z) = (
            build_area.origin.x,
            build_area.origin.z,
            build_area.size.x,
            build_area.size.z,
        );
        let chunk_rect = Rect3D {
            origin: point_to_chunk_coordinates(build_area.origin),
            size: point_to_chunk_coordinates(build_area.max()) - point_to_chunk_coordinates(build_area.origin) + Point3D::new(1, 1, 1),
        };
        info!("Chunk rect: {:?}", chunk_rect);
        info!("Loading chunks...");
        let chunks = provider
            .get_chunks(
                chunk_rect.origin.x,
                chunk_rect.origin.y,
                chunk_rect.origin.z,
                chunk_rect.size.x,
                chunk_rect.size.y,
                chunk_rect.size.z,
            )
            .await?
            .into_iter()
            .map(|chunk| {
                let key = Point2D::new(chunk.x_pos, chunk.z_pos);
                (key, chunk)
            })
            .collect();

        info!("Loading heightmaps...");
        let ground_map = provider
            .get_heightmap(origin_x, origin_z, size_x, size_z, HeightMapType::MotionBlockingNoPlants)
            .await?;
        let ocean_map = provider
            .get_heightmap(origin_x, origin_z, size_x, size_z, HeightMapType::OceanFloorNoPlants)
            .await?;
        let motion_blocking_map = provider
            .get_heightmap(origin_x, origin_z, size_x, size_z, HeightMapType::MotionBlocking)
            .await?;

        Ok(World::from_parts(build_area, chunks, ground_map, ocean_map, motion_blocking_map))
    }

    /// Assemble a World from raw server data: the chunks plus the three
    /// heightmaps exactly as the GDMC server returns them (absolute Y, indexed
    /// `[x][z]`). Derives the local-Y heightmaps, `ground_block_map` and
    /// `ground_biome_map`. Shared by [`World::new`] and [`World::from_snapshot`].
    pub fn from_parts(
        build_area: Rect3D,
        chunks: HashMap<Point2D, Chunk>,
        ground_map: Vec<Vec<i32>>,
        ocean_map: Vec<Vec<i32>>,
        motion_blocking_map: Vec<Vec<i32>>,
    ) -> World {
        let (size_x_usize, size_z_usize) = (build_area.size.x as usize, build_area.size.z as usize);
        let parcel_map = vec![vec![None; size_z_usize]; size_x_usize];
        let district_map = vec![vec![None; size_z_usize]; size_x_usize];

        let ground_height_map = vec![vec![0; size_z_usize]; size_x_usize];
        let ocean_floor_height_map = vec![vec![0; size_z_usize]; size_x_usize];
        let motion_blocking_height_map = vec![vec![0; size_z_usize]; size_x_usize];
        let ground_block_map = vec![vec![Block::new(Default::default(), None, None); size_z_usize]; size_x_usize];
        let build_claim_map = vec![vec![BuildClaim::None; size_z_usize]; size_x_usize];
        let ground_biome_map = vec![vec![Biome::unknown(); size_z_usize]; size_x_usize];

        let mut world = World {
            build_area,
            trimmed_y_range: None,
            parcels: HashMap::default(),
            districts: HashMap::default(),
            parcel_map,
            district_map,
            buildings: Vec::new(),
            next_building_id: 0,
            structures: Vec::new(),
            gate_locations: Vec::new(),
            gate_banner_mounts: Vec::new(),
            tower_guard_posts: Vec::new(),
            tower_bases: Vec::new(),
            structure_anchors: HashMap::default(),
            urban_footprint: None,
            water_distance: std::cell::OnceCell::new(),
            ground_height_map,
            ocean_floor_height_map,
            motion_blocking_height_map,
            build_claim_map,
            chunks,
            ground_biome_map,
            ground_block_map,
            parcel_analysis_data: HashMap::default(),
            district_analysis_data: HashMap::default(),
        };

        let y_offset = build_area.origin.y;
        for x in 0..size_x_usize {
            for z in 0..size_z_usize {
                world.ground_height_map[x][z] = ground_map[x][z] - y_offset;
                world.ocean_floor_height_map[x][z] = ocean_map[x][z] - y_offset;
                world.motion_blocking_height_map[x][z] = motion_blocking_map[x][z] - y_offset;
                // The heightmap value is the first *air* cell above the surface (see
                // `add_non_tree_height` / `analyze_parcel`, which read the surface block at
                // `height - 1`). Sample one block down so `ground_block_map` — and thus
                // `is_water` / `get_ground_block` — actually holds the surface block rather
                // than the air above it. Without the `-1`, `is_water` reported false over
                // open water, letting buildings be placed on water and backfilled.
                // Fall back to a sane default if the chunk/section isn't loaded
                // for this cell rather than aborting the whole world load.
                world.ground_block_map[x][z] = world
                    .get_block(Point3D::new(x as i32, world.ground_height_map[x][z] - 1, z as i32))
                    .unwrap_or_else(|| Block::new(Default::default(), None, None));
                world.ground_biome_map[x][z] = world
                    .get_biome(Point3D::new(x as i32, world.ocean_floor_height_map[x][z], z as i32))
                    .unwrap_or_else(Biome::unknown);
            }
        }

        world
    }

    /// Rebuild a World from a saved [`TerrainSnapshot`] without any HTTP traffic.
    /// `get_block` returns `None` outside the fixture's `kept_y_range`.
    pub fn from_snapshot(fixture: TerrainSnapshot) -> World {
        let chunks = fixture.chunks.into_iter().map(|c| (Point2D::new(c.x_pos, c.z_pos), c)).collect();
        let mut world = World::from_parts(fixture.build_area, chunks, fixture.ground_map, fixture.ocean_map, fixture.motion_blocking_map);
        world.trimmed_y_range = Some(fixture.kept_y_range);
        world
    }

    /// Snapshot the raw terrain inputs (chunks + absolute heightmaps) so this
    /// World can be rebuilt offline with [`World::from_snapshot`]. Take it
    /// before generation: the heightmaps are mutated as the town is built.
    /// Chunk sections outside the terrain band are dropped (see `TerrainSnapshot`).
    pub fn to_snapshot(&self) -> TerrainSnapshot {
        let y = self.build_area.origin.y;
        let abs = |m: &Vec<Vec<i32>>| m.iter().map(|col| col.iter().map(|h| h + y).collect()).collect();
        TerrainSnapshot::new(
            self.build_area,
            self.chunks.values().cloned().collect(),
            abs(&self.ground_height_map),
            abs(&self.ocean_floor_height_map),
            abs(&self.motion_blocking_height_map),
        )
    }

    pub fn get_editor(self) -> Editor {
        Editor::new(self.build_area, self)
    }

    /// Build a synthetic World for offline / dry-run use. No HTTP calls.
    /// Ground is flat at `ground_y` (absolute world Y). Biome = Plains, surface
    /// block = grass. Chunks are empty — `get_block` will return None for any
    /// point, so callers must either guard against missing blocks or use the
    /// editor's block cache.
    pub fn synthetic(build_area: Rect3D, ground_y: i32) -> Self {
        let size_x_usize = build_area.size.x as usize;
        let size_z_usize = build_area.size.z as usize;

        // Heightmaps are stored relative to build_area.origin.y (see World::new).
        let y_local = ground_y - build_area.origin.y;

        let ground_height_map = vec![vec![y_local; size_z_usize]; size_x_usize];
        let ocean_floor_height_map = vec![vec![y_local; size_z_usize]; size_x_usize];
        let motion_blocking_height_map = vec![vec![y_local; size_z_usize]; size_x_usize];
        let ground_block_map = vec![vec![Block::new("minecraft:grass_block".into(), None, None); size_z_usize]; size_x_usize];
        let ground_biome_map = vec![vec![Biome::unknown(); size_z_usize]; size_x_usize];
        let build_claim_map = vec![vec![BuildClaim::None; size_z_usize]; size_x_usize];
        let parcel_map = vec![vec![None; size_z_usize]; size_x_usize];
        let district_map = vec![vec![None; size_z_usize]; size_x_usize];

        World {
            build_area,
            trimmed_y_range: None,
            parcels: HashMap::default(),
            parcel_analysis_data: HashMap::default(),
            districts: HashMap::default(),
            district_analysis_data: HashMap::default(),
            parcel_map,
            district_map,
            buildings: Vec::new(),
            next_building_id: 0,
            structures: Vec::new(),
            gate_locations: Vec::new(),
            gate_banner_mounts: Vec::new(),
            tower_guard_posts: Vec::new(),
            tower_bases: Vec::new(),
            structure_anchors: HashMap::default(),
            urban_footprint: None,
            water_distance: std::cell::OnceCell::new(),
            ground_height_map,
            ground_block_map,
            ocean_floor_height_map,
            ground_biome_map,
            motion_blocking_height_map,
            build_claim_map,
            chunks: HashMap::default(),
        }
    }

    /// Like [`World::synthetic`] but represents an ocean: a flat seabed at
    /// `floor_y` with water up to `water_y`. The ground block map is water and the
    /// heightmaps reflect seabed (ground/ocean floor) vs. sea surface (motion
    /// blocking). Used by the ship generator's offline tests so ships float on a
    /// water flatworld. Note: offline reads only see freshly placed blocks, so the
    /// water here is for live runs and future water-finding, not test readback.
    pub fn synthetic_water(build_area: Rect3D, floor_y: i32, water_y: i32) -> Self {
        let mut world = World::synthetic(build_area, floor_y);

        let floor_local = floor_y - build_area.origin.y;
        let water_local = water_y - build_area.origin.y;

        for row in world.ground_block_map.iter_mut() {
            for block in row.iter_mut() {
                *block = Block::new("minecraft:water".into(), None, None);
            }
        }
        for row in world.ground_height_map.iter_mut() {
            for h in row.iter_mut() {
                *h = floor_local;
            }
        }
        for row in world.ocean_floor_height_map.iter_mut() {
            for h in row.iter_mut() {
                *h = floor_local;
            }
        }
        for row in world.motion_blocking_height_map.iter_mut() {
            for h in row.iter_mut() {
                *h = water_local;
            }
        }

        world
    }

    /// Build an offline editor from a synthetic world. Skips all HTTP traffic —
    /// blocks are written to the editor's in-memory cache only. See
    /// `Editor::new_offline` for the editor-side behavior.
    pub fn get_offline_editor(self) -> Editor {
        Editor::new_offline(self.build_area, self)
    }

    pub fn origin(&self) -> Point3D {
        self.build_area.origin
    }

    pub fn size(&self) -> Point3D {
        self.build_area.size
    }

    pub fn world_rect_2d(&self) -> Rect2D {
        Rect2D {
            origin: Point2D::new(0, 0),
            size: Point2D::new(self.build_area.size.x, self.build_area.size.z),
        }
    }

    pub fn iter_points_2d(&self) -> impl Iterator<Item = Point2D> {
        Rect2D{
            origin: Point2D::new(0, 0),
            size: Point2D::new(self.build_area.size.x, self.build_area.size.z),
        }.iter()
    }

    pub fn get_height_at(&self, point : Point2D) -> Option<i32> {
        cell_2d(&self.ground_height_map, point).copied()
    }

    pub fn get_non_tree_height(&self, point : Point2D) -> Option<i32> {
        let mut height = self.get_height_at(point)?;
        // Walk down through tree blocks to the real surface. If a block read
        // fails (unloaded chunk / out of section range), stop where we are
        // rather than panicking — the height so far is the best estimate.
        while let Some(id) = self.get_block_id(Point3D::new(point.x, height - 1, point.y)) {
            if !id.is_tree() {
                break;
            }
            height -= 1;
        }
        Some(height)
    }

    pub fn get_height_map(&self) -> &Vec<Vec<i32>> {
        &self.ground_height_map
    }

    pub fn get_ground_block_map(&self) -> &Vec<Vec<Block>> {
        &self.ground_block_map
    }

    pub fn get_ground_biome_map(&self) -> &Vec<Vec<Biome>> {
        &self.ground_biome_map
    }

    pub fn get_ocean_floor_height_map(&self) -> &Vec<Vec<i32>> {
        &self.ocean_floor_height_map
    }

    pub fn get_build_claim_map(&self) -> &Vec<Vec<BuildClaim>> {
        &self.build_claim_map
    }

    pub fn set_heights(&mut self, points : &HashSet<Point3D>) {
        let xlen = self.ground_height_map.len() as i32;
        let zlen = self.ground_height_map.first().map_or(0, |col| col.len()) as i32;
        for point in points {
            // Defensive: terrain ops can hand us a cell one past the build-area
            // edge, and these maps have no bounds check (see the is-water OOB
            // gotcha). Those cells aren't ours to flatten, so skip rather than
            // panic.
            if point.x < 0 || point.z < 0 || point.x >= xlen || point.z >= zlen {
                continue;
            }
            self.ground_height_map[point.x as usize][point.z as usize] = point.y;
            self.ocean_floor_height_map[point.x as usize][point.z as usize] = point.y;
        }
    }

    /// Record a column whose liquid was drained and back-filled with solid: the
    /// new surface is solid `block` capped at `surface_air - 1`, with the first
    /// air at `surface_air`. Updates ALL height maps *and* the cached
    /// `ground_block_map` so `is_water` / `get_ground_block` no longer report the
    /// (now removed) liquid here — `set_heights` alone leaves the block cache
    /// stale and `is_water` would keep returning true. No-op out of bounds.
    pub fn set_drained_surface(&mut self, point : Point2D, surface_air : i32, block : Block) {
        if !self.is_in_bounds_2d(point) {
            return;
        }
        let (x, z) = (point.x as usize, point.y as usize);
        self.ground_height_map[x][z] = surface_air;
        self.ocean_floor_height_map[x][z] = surface_air;
        self.motion_blocking_height_map[x][z] = surface_air;
        self.ground_block_map[x][z] = block;
        // The water is gone: rebuild the distance map on its next use.
        self.water_distance = std::cell::OnceCell::new();
    }

    /// Test-only: mark a surface cell as water so `is_water` reports it. Used by the
    /// footprint terrain-clip tests on a synthetic world.
    #[cfg(test)]
    pub fn set_water_for_test(&mut self, point : Point2D) {
        self.ground_block_map[point.x as usize][point.y as usize] =
            Block::new("minecraft:water".into(), None, None);
    }

    // Get height without counting water
    pub fn get_ocean_floor_height_at(&self, point : Point2D) -> Option<i32> {
        cell_2d(&self.ocean_floor_height_map, point).copied()
    }

    pub fn get_motion_blocking_height_at(&self, point : Point2D) -> Option<i32> {
        cell_2d(&self.motion_blocking_height_map, point).copied()
    }

    pub fn get_surface_biome_at(&self, point : Point2D) -> Option<Biome> {
        let height = self.get_ocean_floor_height_at(point)?;
        let point_3d = Point3D::new(point.x, height, point.y);
        self.get_biome(point_3d)
    }

    pub fn get_parcel_at(&self, point : Point2D) -> Option<ParcelID> {
        cell_2d(&self.parcel_map, point).copied().flatten()
    }

    pub fn get_district_at(&self, point : Point2D) -> Option<DistrictID> {
        cell_2d(&self.district_map, point).copied().flatten()
    }

    pub fn add_height(&self, point : Point2D) -> Option<Point3D> {
        Some(Point3D::new(point.x, self.get_height_at(point)?, point.y))
    }

    pub fn add_non_tree_height(&self, point : Point2D) -> Option<Point3D> {
        let mut new_point = Point3D::new(point.x, self.get_height_at(point)?, point.y);
        // Walk down through tree blocks; stop on a failed read rather than panic.
        while let Some(id) = self.get_block_id(new_point + DOWN) {
            if !id.is_tree() {
                break;
            }
            new_point += DOWN;
        }
        Some(new_point)
    }

    pub fn is_in_bounds_2d(&self, point : Point2D) -> bool {
        self.build_area.drop_y().contains(point + self.build_area.origin.drop_y())
    }

    pub fn get_block(&self, point: Point3D) -> Option<Block> {
        self.with_block(point, |name, properties| Block {
            id: name.into(),
            state: properties.clone(),
            data: None,
        })
    }

    /// Like [`get_block`](Self::get_block) but returns only the id, skipping the
    /// clone of the block-state map. For hot scans that only test the id.
    pub fn get_block_id(&self, point: Point3D) -> Option<BlockID> {
        self.with_block(point, |name, _| name.into())
    }

    /// Looks up the palette entry at `point` (local coords) and hands its name and
    /// properties to `f`. Shared by `get_block` and `get_block_id`.
    fn with_block<R>(&self, mut point: Point3D, f: impl FnOnce(&str, &Option<std::collections::HashMap<String, String>>) -> R) -> Option<R> {
        point = point + self.build_area.origin;
        //info!("Getting block at point: {:?}", point); uncomment if needed, but generates way to many lines of logs

        let chunk_coordinates = point_to_chunk_coordinates(point);
        //info!("Chunk coordinates: {:?}", chunk_coordinates);

        let chunk = self.chunks.get(&chunk_coordinates.drop_y())?;
        //info!("Found chunk: {:?}", chunk);

        let Some(section) = chunk.sections.iter().find(|s| s.y == chunk_coordinates.y) else {
            // Fixture worlds drop sections far from the surface: stand in for them.
            let (lo, hi) = self.trimmed_y_range?;
            return if point.y > hi {
                Some(f("minecraft:air", &None))
            } else if point.y < lo {
                Some(f("minecraft:stone", &None))
            } else {
                None
            };
        };

        let block_states = section.block_states.as_ref()?;

        if block_states.data.is_none() {
            let block = block_states.palette.get(0)?;
            return Some(f(block.name.as_str(), &block.properties));
        }

        let data = block_states.data.as_ref()?;

        let block_index = self.get_data_index(data, point)?;
        
        let palette = &block_states.palette;

        palette.get(block_index).map(|block| f(block.name.as_str(), &block.properties))
    }

    pub fn get_biome(&self, mut point: Point3D) -> Option<Biome> {
        point = point + self.build_area.origin;
        let chunk_coordinates = point_to_chunk_coordinates(point);
        let chunk = self.chunks.get(&chunk_coordinates.drop_y())?;
        let section = chunk.sections.iter().find(|s| s.y == (point.y / CHUNK_SIZE))?;
        let biomes = section.biomes.as_ref()?;

        if biomes.data.is_none() {
            return biomes.biomes.get(0).cloned();
        }

        let data = biomes.data.as_ref()?;
        let biome_index = self.get_data_index(data, point)?;
        let biome_list = &biomes.biomes;

        biome_list.get(biome_index).cloned()

    }

    pub fn get_data_index(&self, data : &LongArray, point : Point3D) -> Option<usize> {
        let index = ((point.x.rem_euclid(CHUNK_SIZE)) + (point.z.rem_euclid(CHUNK_SIZE)) * CHUNK_SIZE + (point.y.rem_euclid(CHUNK_SIZE)) * CHUNK_SIZE * CHUNK_SIZE) as usize;

        let indices_per_long = ((CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE) as f32 / data.len() as f32).ceil() as usize;

        let bits = 64 / indices_per_long;
        let long_index = index / indices_per_long;
        let bit_index = index % indices_per_long;

        let long = data.get(long_index)?;
        let block_index = (long >> (bit_index * bits)) & ((1 << bits) - 1);

        Some(block_index as usize)
    }

    pub fn get_ground_block(&self, point: Point2D) -> Option<&Block> {
        cell_2d(&self.ground_block_map, point)
    }

    /// Blocks from `point` to the nearest water column (4-neighbour steps over
    /// the build area), capped at [`WATER_DISTANCE_CAP`]; `None` out of bounds.
    /// Read from the terrain's water (`is_water`), computed on first use and again
    /// after any drain (`set_drained_surface`), so a drained town site reads as
    /// dry ground.
    pub fn water_distance(&self, point: Point2D) -> Option<u16> {
        let map = self.water_distance.get_or_init(|| {
            let (w, d) = (self.ground_block_map.len(), self.ground_block_map.first().map_or(0, Vec::len));
            let mut dist = vec![vec![WATER_DISTANCE_CAP; d]; w];
            let mut queue = std::collections::VecDeque::new();
            for x in 0..w {
                for z in 0..d {
                    if self.ground_block_map[x][z].id.is_water() {
                        dist[x][z] = 0;
                        queue.push_back((x, z));
                    }
                }
            }
            while let Some((x, z)) = queue.pop_front() {
                let next = dist[x][z] + 1;
                if next >= WATER_DISTANCE_CAP {
                    continue;
                }
                for (dx, dz) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                    if nx < 0 || nz < 0 || nx >= w as i64 || nz >= d as i64 {
                        continue;
                    }
                    let (nx, nz) = (nx as usize, nz as usize);
                    if dist[nx][nz] > next {
                        dist[nx][nz] = next;
                        queue.push_back((nx, nz));
                    }
                }
            }
            dist
        });
        cell_2d(map, point).copied()
    }

    pub fn is_water(&self, point : Point2D) -> bool {
        // Out of bounds is dry land, not a panic: callers that sample around a
        // road band / search frontier routinely probe a cell or two past the
        // build edge.
        cell_2d(&self.ground_block_map, point).map_or(false, |b| b.id.is_water())
    }

    pub fn is_water_3d(&self, point : Point3D) -> bool {
        // Missing block (unloaded chunk / out of range) is treated as not water.
        self.get_block(point).map_or(false, |b| b.id.is_water())
    }

    pub fn is_claimed(&self, point : Point2D) -> bool {
        // Out of bounds cells are unclaimable, so treat them as unclaimed.
        cell_2d(&self.build_claim_map, point).map_or(false, |c| *c != BuildClaim::None)
    }

    /// A building id no other building has.
    pub fn new_building_id(&mut self) -> crate::generator::buildings::BuildingID {
        let id = crate::generator::buildings::BuildingID(self.next_building_id);
        self.next_building_id += 1;
        id
    }

    pub fn claim(&mut self, point: Point2D, claim: BuildClaim) {
        if self.is_in_bounds_2d(point) {
            self.build_claim_map[point.x as usize][point.y as usize] = claim;
        } else {
            log::warn!("Tried to claim point {:?} out of bounds", point);
        }
    }

    pub fn get_claim(&self, point : Point2D) -> Option<BuildClaim> {
        if self.is_in_bounds_2d(point) {
            Some(self.build_claim_map[point.x as usize][point.y as usize].clone())
        } else {
            None
        }
    }

    /// The "inside the wall" cell set. Once the urban footprint has been
    /// regularized (see districts/footprint.rs) this returns that footprint;
    /// otherwise it falls back to the raw union of `Urban`-classified districts.
    pub fn get_urban_points(&self) -> HashSet<Point2D> {
        if let Some(footprint) = &self.urban_footprint {
            return footprint.clone();
        }
        self.iter_points_2d()
            .filter(|&point| self.get_parcel_type(point) == Some(ParcelType::Urban))
            .collect()
    }

    /// Whether `point` is inside the urban area / city wall. Uses the regularized
    /// footprint when present, else the district classification.
    pub fn is_urban(&self, point: Point2D) -> bool {
        match &self.urban_footprint {
            Some(footprint) => footprint.contains(&point),
            None => self.get_parcel_type(point) == Some(ParcelType::Urban),
        }
    }

    pub fn get_parcel_type(&self, point: Point2D) -> Option<ParcelType> {
        self.get_district_at(point).and_then(|parcel_id| {
            self.districts.get(&parcel_id).map(|parcel| parcel.data.parcel_type)
        })
    }

    pub fn get_urban_parcels(&self) -> Vec<&Parcel> {
        let World { parcels, districts, district_map, .. } = self;

        parcels.values()
            .filter(|parcel| {
                let origin = parcel.data.origin.drop_y();
                let district_id = district_map[origin.x as usize][origin.y as usize];
                if let Some(district_id) = district_id {
                    if let Some(district) = districts.get(&district_id) {
                        return district.data.parcel_type == ParcelType::Urban;
                    }
                }

                false
            })
            .collect()
    }
}