# Tome

Procedural Minecraft settlement generator in Rust. Talks to a Minecraft server via the GDMC HTTP Interface mod.

## Build & Test

```bash
cargo build
cargo check
cargo test                                      # Most tests need a live Minecraft server
cargo test build_furnished_houses_offline       # Dry-run pipeline — no server needed
cargo test pipeline_invariants_property_test    # 240 buildings × invariant checks
cargo run                                       # Live server: generate, then save fixture + scene and render to output/runs/<seed>/
cargo run -- --full                             # Same, plus the AI-written chronicle book (OpenAI call; off by default)
cargo offline <fixture> [seed]                  # No server: town from a saved terrain fixture -> output/runs/offline-<seed>/ (alias for `cargo run --profile fast -- --offline`: release speed, ~5 s incremental rebuilds)
--weathering none|light|heavy                   # Settlement runs (live or offline): weather every house's exterior shell and every garden wall (walls::weathering; a --spec house that pins its own level keeps it). Heavy by default (`--weathering none` builds plain blocks); each house rolls its age between 0.75x and 1x its level's. Each house's wetness comes from the biome under it (Climate::base_wetness) plus the water nearby (World::water_distance, fading over 32 blocks), each garden wall's the same at the wall
--culture medieval|desert|japanese              # Settlement runs (live or offline): build this culture instead of the one drawn from the build area's climate (weathering still follows the real biome)
--spec <file.yaml> [--spec ...]                 # Settlement runs (live or offline): build these house specs into the settlement, each on the first road slot it fits (before ordinary houses take it), turned so its front (`site.front_door`, else south) faces the road; a `site.origin` inside the build area anchors it to the nearest road slot that fits instead (built before every other house); open palette/colour take the district's. Refused specs and ones no lot fits are printed and listed in metrics.json (`spec_houses`, `specs_unplaced`)
cargo render <scene> [out_dir] [--light <mode>] [--region x,z,w,h] [--px N] # Re-render a saved settlement.scene, no server (alias for `cargo run --profile fast -- --render`); also writes viewer.html; --light day|night|dusk|<0..1> also writes every view lit into <out_dir>/lit-<mode>/ (see Lighting); --region keeps only that box (absolute corner x,z, width along x, depth along z, every height) for every view and the viewer, into region_<x>_<z>_<w>x<h>/ beside the scene unless out_dir is given; --px sets pixels per block (default 4, iso tile twice that)
cargo view <scene> [out.html] [--light day|night|dusk|<0..1>]   # First-person 3D viewer of a saved scene as one self-contained HTML file (default viewer.html beside the scene), textured from the client jar's block models when one is found (see Textures; flat colours otherwise); open it in Chrome, click to look, WASD/Space/Shift to fly, F walk, P screenshot; HUD shows /tp coords. --light bakes Minecraft-style lighting into the page (sky + lamps, smooth per vertex, see Lighting) and writes viewer-<day|night|dusk|light0.30>.html instead; without it the page is unchanged
cargo run --profile fast -- --houses [--culture medieval|desert|japanese] [--seed N] [--count N] [--size cottage|house|hall|manor|mixed] [--rects "x,z,w,h;..."] [--jetty] [--weathering none|light|heavy] [--px N] [--light day|night|dusk|<0..1>]   # No server: houses on a flat world, per-house crops + a perspective inside every room (<house>_rooms.png sheet) + ASCII plans + `<house>.spec.yaml` (the house's resolved spec, see docs/plans/house_spec.md) + houses.json + town.scene (re-render, view or --compare it like a town) -> output/houses/<culture>-<seed>/ ; --rects pins the footprint (plot-relative, core first) so one shape can be checked under every roof style; --light lights the room views (sky + lamps, see Lighting) into output/houses/<culture>-<seed>-<day|night|...>/; --weathering none|light|heavy sets every house's exterior-shell weathering (foundation, walls, frame, roof, windows; heavy by default; fills an open spec field; a non-default level's output dir gains -weathering-<level>, houses.json each house's `weathering` counts, and per house `<house>_heat*.png` heat-map renders: every shell block recoloured by its scores: wear green -> yellow (still clean) -> orange -> red -> purple, wet cyan -> blue, dry light grey -> white; see docs/plans/house_weathering.md). Settlement runs with `--out +closeups` write the same heat maps per house
cargo run --profile fast -- --houses --spec <file.yaml> [--spec ...] [--count N] [--seed N]   # Build house specs (buildings_v2/spec.rs): one house per spec, or --count N of each as a sweep (only open fields vary) -> output/houses/spec-<stem>[-xN]/ with each house's resolved .spec.yaml; flags fill open fields; unknown keys and unbuildable pins are refused with every problem listed, off-character pins (other culture's roof, floors/wings outside the size class) print a `note:` and build. Try docs/examples/house_specs/*.yaml; every field and its values: docs/house_spec_schema.md
--out <list> | --out +x,-y                      # Any run (live, offline, --houses): pick the artifacts written (src/outputs.rs): snapshot (old name: fixture), scene, renders, metrics, specs, viewer, closeups, all, none. `closeups` (settlement runs) renders every house into closeups/house_<n>_*: the same set `--houses` writes per house (iso corners, top, elevations, a view inside every room, per-storey cutaways), cropped to the house plus a few blocks of street, with every other house left out from its ground floor up (the editor tags each house's blocks with an owner, `Editor::set_owner`) so no neighbour blocks a camera; ~0.25 s per house. A plain list replaces the defaults, +/- items adjust them. Settlement default: snapshot, scene, renders, metrics (specs and viewer off; `--out +specs` for house specs, `--out none` to only generate). --houses default: scene, renders, metrics, specs (renders are always written there). Skipped artifacts are not deleted from an earlier run.
cargo run --profile fast -- --gardens [--culture medieval|desert|japanese|all] [--seed N] [--count N] [--all-features] [--culture-file f.yaml] [--live [--at x,z]]   # No server unless --live: test streets of houses on fixed plots, one per density ring, gardened with the real planner and furnisher, each culture's layouts cycled, every third garden walled, --all-features gives every garden a rare feature, --culture-file gardens every street with that style file -> output/gardens/<culture>-<seed>/; --live builds into the build area (offset --at) and teleports the players there. Check garden changes here before a town run
cargo run --profile fast -- --furniture <name,...> [out_dir]   # No server: each furniture item alone in a walled corner, two lit 3/4 views -> output/furniture/<name>.png + sheet.png; check new pieces here before they go into rooms
cargo run --profile fast -- --ramps [out_dir] [--blocks a,b,...]   # No server: every material chain (weathering ramps = `more_worn` chains, shade chains = darker->lighter) measured from the client jar's side textures in OKLab (L, chroma, hue, texel spread) and flagged where a step is too big (dE > 0.10), too faint to see (dE < 0.03), changes hue or reverses; table -> stdout + output/ramps/ramps.txt, texture swatches -> ramps.png (one row per chain), all materials ranked by lightness; --blocks "a,b,c;d,e" measures candidate chains of raw block ids the same way (each `;` group a chain, in order, drawn as extra rows), for trying ramps before writing material files. Material connections are validated at load (unknown ids, contradicting reverse links, loops fail `Material::load`); see docs/plans/house_weathering.md
cargo run -- --snapshot <path>                  # Capture terrain only from the live server (~2 s)
cargo run -- --compare <a.scene> <b.scene> [out_dir]  # Block diff of two scenes: table + diff.json + diff_top.png (red only-A, green only-B, yellow changed) into out_dir (default: A's dir)
```

### Saved towns and renders

Every run leaves a dossier under `output/runs/<seed>/` (or `offline-<seed>/`): `terrain.fixture.nbt.gz` (chunks + heightmaps, taken before generation), `settlement.scene` (terrain surface + every placed block, gzip text, palette-interned `id[state]` strings) and PNG renders (`top.png` hill-shaded top-down, `iso_se.png`/`iso_nw.png` isometric, `elev_{south,north,east,west}.png`, described in `index.txt`), plus `metrics.json` (`SettlementReport` from `src/generator/report.rs`: counts per stage, NPC jobs, stage timings, returned by `generate_settlement_with`). With `--out +specs` it also holds `houses/house_<n>.spec.yaml`, one resolved `HouseSpec` (`src/generator/buildings_v2/spec.rs`) per buildings_v2 house in build order, footprint relative to the house's own bounds and `site` saying where it stands. Read the PNGs before asking for an in-game check. `src/render/` is the renderer (`render_all`, `render_views` with a region crop for one building); `Editor::capture_scene` builds the scene; `src/editor/terrain_snapshot.rs` is the saved terrain (`TerrainSnapshot`).

### Textures

The renderers read Minecraft's own block models and textures from a client jar (`src/render/assets.rs`): `TOME_MC_JAR=<path>` names it, else the newest numbered release under `%USERPROFILE%\curseforge\minecraft\Installersions\` or `.minecraftersions\` is used (`TOME_MC_VERSION=1.21.11` pins one; `TOME_NO_TEXTURES=1` turns textures off). Loading takes ~0.5 s once per process. A block string resolves through `blockstates/<id>.json` (missing properties get defaults, inferred stair shapes and fence links are synthesised first) to model elements with per-face textures; the perspective view samples texels per ray, and the flat views (iso, top-down, elevations) box-filter them per pixel through `src/render/texel.rs` (cut-out texels show what is behind; models with freely rotated elements, such as flowers, torches and banners or signs turned between the four sides, are drawn by casting the view's rays through their elements, `texel::ray_hits`, except that top-down keeps a flat-colour square for one that shows nothing from above, like a flower's crossed planes). Chests, beds, signs (standing, wall, hanging), decorated pots and banners, which the game draws from entity sheets, get block models built from `textures/entity/` in `src/render/entity.rs`: each is a list of boxes in the game's own `texOffs(u, v).addBox(w, h, d)` terms plus how its state picks a model, with wood and colour variants taken from the sheets present (check new ones with the `specimen_*` items in `--furniture`). Models may reach past their cell (a standing sign's board, a pot's neck): `VoxelGrid` records which cells they reach into (`overhangs_into`) and every view draws those parts there: the perspective ray caster keeps the hits inside the cell it is in, the flat views clip each model to every cell it lies in (iso masks per material and cell offset, top-down and elevation face stamps merged per cell) and paint each piece with that cell, lit from it; scenes without such models render byte-identically to before. Banner flags are baked per design the way `BannerRenderer` layers them (`src/render/banner.rs`: cloth, base layer in the banner colour, each pattern mask tinted by its dye); the editor writes a banner's block-entity patterns into the scene as a render-only `patterns=cross:red+border:black` state (`block_string`), which never goes to the server. Blocks still without an element model (fluids) and blocks the jar lacks keep the hand-written shape and colour from `colors.rs` / `shape.rs`, which also still decide translucency. Nothing from the jar is stored in the repo.

### Lighting

Off by default; renders are byte-identical unless a renderer is handed a `Lighting { daylight, smooth }` (`src/render/light.rs`). `LightMap::new(&VoxelGrid)` computes Minecraft's sky light (15 under open sky, straight down undiminished, -1 per block into shade) and block light (emitter table in `light.rs`, -1 per block) for every cell in ~1 s for a 160M-cell town; opaque full cubes stop light, partial opaque blocks only through the faces their shape covers (so slab and stair roofs darken attics), water and leaves (opacity 1) dim even straight-down sky light. `brightness(x, y, z, daylight)` maps the brighter channel through the game's ramp over an ambient floor (`AMBIENT`, level 0 stays visible); `face_light_at` is the smooth-lit (corner-averaged, AO-darkened) variant, and the module doc says how a face should be lit; `LightSampler` adds the per-channel colour (warm block light, white sky by day, moonlight blue at night). The perspective views take it through `PerspectiveOptions`; the flat views (iso, top-down, elevations) through `RenderOptions.lighting` / the `render_*_with(.., Option<&Lit>)` variants, with `src/render/lit.rs` lighting each face from the cell on its outside (smooth corners once per face, a bilinear blend and multiply per pixel; outside cells beyond the grid count as open sky) and samples behind the first (water, through glass) by their own cell; the sky background dims too. `--houses --light <mode>` lights the room views and the exterior crops (output in `output/houses/<culture>-<seed>-<mode>/`), `--render <scene> --light <mode>` reports the town's light-map timing and levels and writes the lit views beside the unlit ones into `<out_dir>/lit-<mode>/`. Lighting the 800x800 savanna town costs ~1 s for the map, then ~1.7x on the iso (1.4 s vs 0.85 s), ~1.45x on the top view and ~1.1x on the elevations. `brightness(x, y, z, daylight)` maps the brighter channel through the game's ramp over an ambient floor (`AMBIENT`, level 0 stays visible); `face_light_at` is the smooth-lit (corner-averaged, AO-darkened) variant, and the module doc says how a face should be lit so the flat views can follow. Today the perspective views use it (`PerspectiveOptions`, `--houses --light`) and so does the first-person viewer (`cargo view <scene> --light <mode>`: `src/render/viewer.rs` samples `LightSampler::face_corners_rgb` at every face's corners — the outside neighbour for boundary faces, the block's own cell for inner faces of a partial shape — and embeds 4 x rgb light factors per face that the page multiplies into its vertex colours, so the GPU interpolates the smooth lighting; full-cube faces still greedy-merge, but only across cells whose quantised corner light is identical, so a lamp pool or a shadow stays per cell while a sunlit meadow stays a few quads; the sky/fog takes `sky_rgb` and the HUD names the mode; a town's light map takes ~70 ms and the lit page is about twice the unlit one).

### Determinism

Generation is deterministic in the seed only because generator code imports `crate::util::{HashMap, HashSet}` (fixed hasher, `src/util/stable_hash.rs`). Never use `std::collections::{HashMap, HashSet}` in generator/editor/geometry code (`Block.state` is the exception and stays std). Construct with `default()` / `from_iter` / `with_capacity_and_hasher`. Regression check: `TOME_FIXTURE=<fixture> cargo test --release offline_settlement_is_deterministic -- --ignored`.

### Offline / dry-run mode

`World::synthetic(build_area, ground_y)` builds a flat world without any HTTP traffic, and `Editor::new_offline` (or `World::get_offline_editor`) produces an editor that short-circuits `flush_buffer` and `place_block_no_update`. Block placements still land in `block_cache` so reads stay consistent, but nothing reaches the server. Use this for iterating on buildings_v2 generator logic and blueprint output locally. `build_furnished_houses_offline` in `src/generator/buildings_v2/rooms/test.rs` is the canonical example.

### Diagnostics

- Every run tees its log to `output/logs/<date>/run_<time>.log` (`src/util/logging.rs`, level from `RUST_LOG`); old logs are pruned to the newest 500 MB at startup. Keep per-block or per-cell messages at `trace!`.
- `render_ascii(&Blueprint)` in `src/generator/buildings_v2/blueprint.rs` produces a terminal-friendly per-floor ASCII dump with BR cells (`*`), stairs (arrows + `/`), doors, windows, and furniture (single-character codes). `build_furnished_houses_offline` writes both SVG and `.txt` ASCII per building under `output/`. Use the ASCII dump when diagnosing cell-level layout issues — it's much faster to read than SVG XML.
- `check_building_invariants(&frame, &room_plan)` in `rooms/mod.rs` asserts that (a) every interior-edge cell has an actual wall block on its outside, and (b) every `BlockedReachable` cell has a walkable neighbor after furnishing. Called by `run_furnished_houses_pipeline` per building.
- `pipeline_invariants_property_test` runs 12 buildings × 20 seeds through the offline pipeline with invariant checks — the canonical regression guard for furnish/rooms/walls changes. Runs in ~7 seconds.

### CellState semantics

- `Empty` — walkable, open for furniture placement.
- `Blocked` — has a block, not walkable, not placeable (stair step blocks, furniture cells, walls).
- `BlockedReachable` — not walkable, not placeable, must have a walkable neighbor (furniture approach cells like chest fronts). Check the invariant tests if you're introducing new BR state.
- `UnblockedReachable` — walkable, not placeable (door entrances, stair landings/approaches, stair tops, attic ladder cells, window ceilings). Use this for cells the player walks *through* or *on*, not cells adjacent to furniture.

## Pull requests

A PR should be a single feature at a time.
PRs for visual features carry pictures in the description: the feature itself, or before/afters when it changes something that already exists. Pick views where the change is easy to see, and caption them. `gh` can't upload images, so push the PNGs to the `pr-images` branch (orphan, never merged) under `<pr number>/` and link them as `https://raw.githubusercontent.com/Jandhi/Tome/pr-images/<pr number>/<file>.png`. Don't commit images to feature branches.

## Layout

- `src/main.rs` — entry point, declares all top-level modules (no `lib.rs`)
- `src/editor/` — `Editor` (block writes, RefCell interior mutability) and `World` (heightmaps, chunks, parcels, build claims)
- `src/generator/` — parcels, buildings, buildings_v2, materials, terrain, paths, nbts, chronicle, style
- `src/geometry/` — Point2D, Point3D, Rect2D, Rect3D, Cardinal, Voronoi
- `src/minecraft/` — Block, BlockID, BlockForm, Chunk, Biome
- `src/http_mod/` — async GDMC HTTP client (reqwest + retry)
- `src/noise/` — seed-based deterministic RNG
- `src/data/` — `Loadable` trait: generic JSON loader from `data/` directory tree
- `data/` — JSON files: materials, palettes, building wall/roof components and sets, NBT structures, forests; YAML: furniture, rooms, garden styles (`data/gardens/`)

## Key Patterns

- **Coordinates**: X (east/west), Y (up/down), Z (north/south). 2D maps indexed `map[x][z]`.
- **Editor RefCell**: block_buffer, block_cache use interior mutability. Never hold borrows across `.await`.
- **Loadable trait** (`src/data/loadable.rs`): implement `path()`, `get_key()`, `post_load()` to auto-load JSON from `data/<path>/`.
- **RNG**: `noise::RNG` — seed-based. Use `rng.derive()` for child RNGs.
- **Errors**: `anyhow::Result` throughout.
- **Async**: Tokio runtime. Generation is single-threaded; I/O is async. Block writes batched (~32) then flushed via HTTP.
- **Tests**: `#[cfg(test)] mod tests` in `test.rs` files, using `#[tokio::test]`.
- **Block struct** (`src/minecraft/block.rs`): `Block { id: BlockID, state: Option<HashMap<String,String>>, data: Option<String> }`. Constructed via `Block::new()`, `Block::from_id()`, or `"block_id".into()`. States hold facing, part, type, etc. `string_to_block()` parses `"id[key=val,...]"` format.
- **Data-driven**: materials, palettes, wall/roof components all defined in JSON. Styles (e.g. `Style::Medieval`) select which sets to use.
- Rust 2021 edition, stable MSVC toolchain, `.env` for API keys (dotenv).

## buildings_v2 Pipeline

Modules must run in order: `footprint` → `foundation` → `frame` → `walls` (build_segments, place_doors) → `floors` (place_floors) → `walls` (place_wall_infill, place_frame, place_openings) → `roof` → `rooms` → `furnish`

SizeClass controls shape: Cottage (small, 1 floor), House (1-2 floors), Hall (2-3 floors, complex), Manor (2-3 floors, largest).

## Settlement Pipeline

`generate_parcels()` → `get_city_blocks_and_off_limits()` (Voronoi partition of urban area) → per-block building placement. City block inner points become a `Plot` for buildings_v2.

Town density is graded by distance from the town centre (core, middle and outer rings), and every town house gets a plot behind it and a back door onto it; see the module doc of `city_houses/plots.rs`. Every building has its own id (`World::new_building_id`). Each plot is laid out as a garden in its culture's style: see the module doc of `open_space/garden.rs`; the choices live in `data/gardens/<culture>.yaml` (every key in `data/gardens/README.md`), and fences are planned town-wide (`plots::plan_fences`). Rare garden features are set pieces (`open_space/set_pieces.rs`: small structures any open space places whole by name, built from a palette where the caller has one, else the open-space theme; plazas and parks build their centrepieces there too); culture files pick a garden's by name.

## Palette Merging

Roof material variety: merge a roof-only palette onto the base via `base_palette.clone().merged_with(&roof_palette)`. Roof palettes live in `data/palettes/roofs/` and only define `primary_roof` + `secondary_roof`.
