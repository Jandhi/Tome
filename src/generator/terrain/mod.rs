mod forest;
mod plants;
mod pond;
#[cfg(test)]
mod test;
mod tree;
mod tree_cutter;
mod tree_feature;
mod terraforming;

pub use forest::Forest;
pub use plants::bamboo_clump;
pub use pond::{carve_pond, Pond, PondSize};
pub use forest::ForestId;
pub use tree::Tree;
pub use tree::{generate_tree, wood_palette};
pub use tree_cutter::*;
pub use tree_feature::{generate_tree_feature, tree_feature_id};
pub use terraforming::*;