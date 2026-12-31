pub use serde_derive::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct BlockID(String);

impl From<&str> for BlockID {
    fn from(s: &str) -> Self {
        BlockID(s.to_string())
    }
}

impl BlockID {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The id with any `minecraft:` namespace stripped. Block ids arrive from the
    /// server (and the synthetic world) fully qualified — e.g. `minecraft:water` —
    /// so exact-match checks below must compare against the un-namespaced name or
    /// they silently never match.
    fn name(&self) -> &str {
        self.0.strip_prefix("minecraft:").unwrap_or(&self.0)
    }

    /// Ice — frozen water. A frozen lake/ocean reads as solid ground to the raw
    /// heightmap, so [`is_water`](Self::is_water) counts it as water to keep roads,
    /// buildings, and routers off frozen water bodies the same as open water.
    pub fn is_ice(&self) -> bool {
        matches!(self.name(), "ice" | "packed_ice" | "blue_ice" | "frosted_ice")
    }

    pub fn is_water(&self) -> bool {
        matches!(
            self.name(),
            "water" | "flowing_water" | "bubble_column" | "kelp" | "kelp_plant"
        ) || self.is_ice()
    }

    pub fn is_lava(&self) -> bool {
        matches!(self.name(), "lava" | "flowing_lava")
    }

    /// Any fluid the city terraform must drain — water (and its column blocks)
    /// plus lava. Used by `force_height` so the settlement is left with NO
    /// standing liquid, not just no water.
    pub fn is_liquid(&self) -> bool {
        self.is_water() || self.is_lava()
    }

    pub fn is_tree(&self) -> bool {
        let name = self.name();
        name.contains("log")
            || name.contains("leaves")
            || name.contains("_stem")
            || name.contains("_wood")
            // Mangrove (and nether) roots + propagules: skipped in the ground
            // heightmap (`get_non_tree_height`) so walls/buildings sit on the mud
            // below them, not perched on the root tangle.
            || name.contains("roots")
            || name.ends_with("_propagule")
            // Huge-mushroom caps (red/brown_mushroom_block) match none of the
            // above, so the tree logger left them floating after stripping the
            // stem. Fold the mushroom blocks in so they're cleared like any tree.
            || self.is_mushroom()
            // What hangs on a tree goes with it, or felling leaves it in the air.
            || self.is_tree_hanger()
    }

    /// What hangs on a tree: vines, cocoa pods and bee nests.
    pub fn is_tree_hanger(&self) -> bool {
        matches!(self.name(), "vine" | "cocoa" | "bee_nest")
    }

    pub fn is_vine(&self) -> bool {
        self.name() == "vine"
    }

    pub fn is_leaves(&self) -> bool {
        self.name().contains("leaves")
    }

    /// The blocks that make up huge mushrooms (e.g. dark oak forests): the red /
    /// brown caps plus the stem. The stem also matches `is_tree` via `_stem`, but
    /// the cap blocks do not on their own — `is_tree` folds this in so the logger
    /// clears whole mushrooms instead of leaving the caps floating.
    pub fn is_mushroom(&self) -> bool {
        matches!(
            self.name(),
            "red_mushroom_block" | "brown_mushroom_block" | "mushroom_stem"
        )
    }

    /// A log / stripped log / wood / stem / hyphae — the axis-rotatable wood
    /// pillars. Goes through `name()` so it matches `minecraft:`-namespaced ids.
    pub fn is_log(&self) -> bool {
        let name = self.name();
        name.ends_with("_log") || name.ends_with("_wood") || name.ends_with("_stem") || name.ends_with("_hyphae")
    }

    /// True if this block accepts an `axis` blockstate (logs/pillars + a handful
    /// of stone columns). Anything else must not be placed with an `axis`, or the
    /// server rejects the placement and the block silently vanishes.
    pub fn is_axis_block(&self) -> bool {
        if self.is_log() {
            return true;
        }
        let name = self.name();
        name.ends_with("_pillar")
            || matches!(
                name,
                "basalt"
                    | "polished_basalt"
                    | "deepslate"
                    | "bone_block"
                    | "bamboo_block"
                    | "stripped_bamboo_block"
                    | "muddy_mangrove_roots"
                    | "hay_block"
                    | "chain"
                    | "iron_chain"
                    | "ochre_froglight"
                    | "verdant_froglight"
                    | "pearlescent_froglight"
            )
    }

    /// Land plants that stand on the surface without blocking motion: grasses,
    /// ferns, bushes, flowers (one and two blocks tall), saplings, leaf litter and
    /// small mushrooms. Not the underwater ones (seagrass, kelp).
    pub fn is_vegetation(&self) -> bool {
        let name = self.name();
        if name.contains("sea") || name.contains("kelp") || name.ends_with("_block") {
            return false;
        }
        name.contains("grass")
            || name.contains("fern")
            || name.contains("bush")
            || name.contains("tulip")
            || name.ends_with("_sapling")
            || name.ends_with("mushroom")
            || matches!(
                name,
                "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "oxeye_daisy"
                    | "cornflower" | "lily_of_the_valley" | "wither_rose" | "torchflower"
                    | "lilac" | "peony" | "sunflower" | "pitcher_plant" | "pink_petals"
                    | "wildflowers" | "leaf_litter" | "open_eyeblossom" | "closed_eyeblossom"
                    | "cactus_flower"
            )
    }

    /// What the no-plants heightmap looks through: [`is_vegetation`](Self::is_vegetation)
    /// plus snow layers.
    pub fn is_ground_cover(&self) -> bool {
        self.is_vegetation() || self.name() == "snow"
    }

    pub fn is_air(&self) -> bool {
        matches!(self.name(), "air" | "cave_air" | "void_air")
    }

    /// True for any colored bed. Placing a bed foot with block updates on makes
    /// the server auto-spawn the head, duplicating the half the NBT already
    /// contains — so beds must be pasted update-free.
    pub fn is_bed(&self) -> bool {
        self.name().ends_with("_bed")
    }

    /// A structure void marks "leave whatever is already here" in an NBT — it must
    /// be skipped at placement, never written, or it punches invisible holes in the
    /// terrain a structure is meant to sit on (e.g. the foundation layers of a mine).
    pub fn is_structure_void(&self) -> bool {
        self.name() == "structure_void"
    }

    /// Natural terrain a road may carve through: untouched ground plus the
    /// dirt/sand fill that terraforming (`force_height`, foundation blends)
    /// lays down. Deliberately excludes every structure block.
    pub fn is_natural_ground(&self) -> bool {
        matches!(
            self.name(),
            "dirt" | "grass_block" | "coarse_dirt" | "rooted_dirt" | "podzol" | "mycelium"
                | "sand" | "red_sand" | "sandstone" | "gravel" | "clay" | "mud"
                | "stone" | "dirt_path" | "snow" | "moss_block"
        )
    }
}

impl Default for BlockID {
    fn default() -> Self {
        BlockID("air".to_string())
    }
}