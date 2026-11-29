use crate::util::HashMap;
use serde_derive::{Serialize, Deserialize};

use crate::{data::Loadable, editor::Editor, generator::materials::{feature::{map_features, MaterialParameters}, MaterialFeature}, geometry::Point3D, minecraft::{Block, BlockForm, BlockID}, noise::RNG};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MaterialId(String);

impl MaterialId {
    pub fn new(id: String) -> Self {
        MaterialId(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for MaterialId {
    fn from(id: &str) -> Self {
        MaterialId(id.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Material {
    id : MaterialId,
    connections : Option<MaterialConnections>,
    blocks : HashMap<BlockForm, MaterialBlocks>,
    /// The folder under `data/materials/` the material came from (`wood`,
    /// `stone`, `misc`, ...); empty when built in code.
    #[serde(skip)]
    group : String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum MaterialBlocks {
    Block(BlockID),
    Blocks(HashMap<BlockID, f32>),
}

impl Material {
    /// The material's group: its folder under `data/materials/`.
    pub fn group(&self) -> &str {
        &self.group
    }

    pub fn id(&self) -> &MaterialId {
        &self.id
    }

    pub fn more(&self, feature: MaterialFeature) -> Option<&MaterialId> {
        self.connections.as_ref().and_then(|connections| match feature {
            MaterialFeature::Shade => connections.lighter.as_ref(),
            MaterialFeature::Wear => connections.more_worn.as_ref(),
            MaterialFeature::Moisture => connections.wetter.as_ref(),
            MaterialFeature::Decoration => connections.more_decorated.as_ref(),
        })
    }

    pub fn less(&self, feature: MaterialFeature) -> Option<&MaterialId> {
        self.connections.as_ref().and_then(|connections| match feature {
            MaterialFeature::Shade => connections.darker.as_ref(),
            MaterialFeature::Wear => connections.less_worn.as_ref(),
            MaterialFeature::Moisture => connections.drier.as_ref(),
            MaterialFeature::Decoration => connections.less_decorated.as_ref(),
        })
    }

    /// The weathering ramp starting at `base`: `base` followed by its
    /// `more_worn` chain, clean -> weathered. Stops at a missing id (load-time
    /// validation rules that out) or a repeat.
    pub fn ramp(base: &MaterialId, materials: &HashMap<MaterialId, Material>) -> Vec<MaterialId> {
        Self::chain(base, materials, |m| m.more(MaterialFeature::Wear))
    }

    /// The damp ramp starting at `base`: `base` followed by its `wetter`
    /// chain, dry -> mossy. Same rules as [`Material::ramp`].
    pub fn wetter_ramp(base: &MaterialId, materials: &HashMap<MaterialId, Material>) -> Vec<MaterialId> {
        Self::chain(base, materials, |m| m.more(MaterialFeature::Moisture))
    }

    /// The charring ramp starting at `base`: `base` followed by its
    /// `charred` chain, clean -> scorched -> charred (a burnt house). Same
    /// rules as [`Material::ramp`].
    pub fn charred_ramp(base: &MaterialId, materials: &HashMap<MaterialId, Material>) -> Vec<MaterialId> {
        Self::chain(base, materials, |m| m.connections.as_ref().and_then(|c| c.charred.as_ref()))
    }

    /// The bleaching ramp starting at `base`: `base` followed by its `drier`
    /// chain, fresh -> sun-bleached. Same rules as [`Material::ramp`].
    pub fn drier_ramp(base: &MaterialId, materials: &HashMap<MaterialId, Material>) -> Vec<MaterialId> {
        Self::chain(base, materials, |m| m.less(MaterialFeature::Moisture))
    }

    fn chain(
        base: &MaterialId,
        materials: &HashMap<MaterialId, Material>,
        step: impl Fn(&Material) -> Option<&MaterialId>,
    ) -> Vec<MaterialId> {
        let mut ramp = vec![base.clone()];
        let mut current = base;
        while let Some(next) = materials.get(current).and_then(&step) {
            if ramp.contains(next) || !materials.contains_key(next) {
                break;
            }
            ramp.push(next.clone());
            current = next;
        }
        ramp
    }
}

/// Every problem with the materials' `connections`: links to ids that don't
/// exist, links whose reverse points elsewhere (`a.darker = b` with
/// `b.lighter = c`; an absent reverse is fine), and loops along one direction. `more()`/`less()` walk
/// these chains unchecked, so a bad link becomes a panic or a hang the first
/// time a feature value leaves 0.5.
pub fn connection_problems(materials: &HashMap<MaterialId, Material>) -> Vec<String> {
    use super::feature::MATERIAL_FEATURE_TRAVERSAL_ORDER;

    let mut problems = Vec::new();
    let mut ids: Vec<&MaterialId> = materials.keys().collect();
    ids.sort_by(|a, b| a.as_str().cmp(b.as_str()));

    for id in &ids {
        let material = &materials[*id];
        for feature in MATERIAL_FEATURE_TRAVERSAL_ORDER {
            for (dir, link, back) in [
                ("more", material.more(feature), true),
                ("less", material.less(feature), false),
            ] {
                let Some(target) = link else { continue };
                let Some(target_material) = materials.get(target) else {
                    problems.push(format!(
                        "{}: {:?} {} link points at unknown material '{}'",
                        id.as_str(), feature, dir, target.as_str()
                    ));
                    continue;
                };
                // The reverse link may be absent (two ramps can merge into one
                // weathered step), but if it is set it must point back.
                let reverse = if back { target_material.less(feature) } else { target_material.more(feature) };
                if reverse.is_some() && reverse != Some(*id) {
                    problems.push(format!(
                        "{}: {:?} {} link to '{}' is not mirrored (its reverse is {:?})",
                        id.as_str(), feature, dir, target.as_str(), reverse.map(|r| r.as_str())
                    ));
                }
            }

            // Loop check along the `more` direction (mirrored links make the
            // `less` direction the same cycle reversed).
            let mut seen = vec![*id];
            let mut current = *id;
            while let Some(next) = materials.get(current).and_then(|m| m.more(feature)) {
                if next == *id {
                    problems.push(format!("{}: {:?} chain loops back to itself", id.as_str(), feature));
                    break;
                }
                if seen.contains(&next) {
                    break; // a loop not through `id`; reported from its own members
                }
                seen.push(next);
                current = next;
            }
        }
    }
    // `charred`: a one-way chain, so only unknown ids and loops.
    for id in &ids {
        let charred = |m: &Material| m.connections.as_ref().and_then(|c| c.charred.clone());
        let Some(first) = charred(&materials[*id]) else { continue };
        if !materials.contains_key(&first) {
            problems.push(format!("{}: charred link points at unknown material '{}'", id.as_str(), first.as_str()));
            continue;
        }
        let mut seen = vec![(*id).clone()];
        let mut current = first;
        loop {
            if current == **id {
                problems.push(format!("{}: charred chain loops back to itself", id.as_str()));
                break;
            }
            if seen.contains(&current) {
                break;
            }
            seen.push(current.clone());
            match materials.get(&current).and_then(charred) {
                Some(next) => current = next,
                None => break,
            }
        }
    }
    problems
}

impl Material {
    /// Whether this material can express `form`, directly or via the
    /// structural fallback to its plain `Block`.
    pub fn has_form(&self, form: &BlockForm) -> bool {
        self.blocks.contains_key(form)
            || (form.falls_back_to_block() && self.blocks.contains_key(&BlockForm::Block))
    }

    pub fn get_block(&self, form: &BlockForm, rng : &mut RNG) -> Option<&BlockID> {
        let blocks = self.blocks.get(form).or_else(|| {
            if form.falls_back_to_block() {
                self.blocks.get(&BlockForm::Block)
            } else {
                None
            }
        })?;
        match blocks {
            MaterialBlocks::Block(block_id) => Some(block_id),
            MaterialBlocks::Blocks(hash_map) => Some(rng.choose_weighted(hash_map)),
        }
    }

    pub async fn place_block(&self, editor: &Editor, point: Point3D, form: BlockForm, materials: &HashMap<MaterialId, Material>, state: Option<&std::collections::HashMap<String, String>>, data: Option<&String>, parameters: MaterialParameters, rng: &mut RNG, is_forced: bool) {
        let material = map_features(&parameters, self.id(), materials);
        
        if let Some(block_id) = materials.get(&material).unwrap().get_block(&form, rng) {
            editor.place_block_options(&Block{
                id: block_id.clone(),
                state: state.cloned(),
                data: data.cloned(),
            }, point, is_forced).await;
        } else {
            log::warn!("No block found for material {} with form {:?}", self.id().0, form);
        }
    }

    pub fn get_form(&self, id : &BlockID) -> Option<BlockForm> {
        for (form, blocks) in &self.blocks {
            match blocks {
                MaterialBlocks::Block(block_id) => {
                    if *block_id == *id {
                        return Some(*form);
                    }
                },
                MaterialBlocks::Blocks(blocks_map) => {
                    if blocks_map.contains_key(id) {
                        return Some(*form);
                    }
                }
            }
        }

        None
    }
}

impl Loadable<'_, Material, MaterialId> for Material {
    fn get_key(item: &Material) -> MaterialId {
        item.id.clone()
    }

    fn path() -> &'static str {
        "materials"
    }

    fn loaded_from(item: &mut Material, path: &std::path::Path) {
        // The first folder under `materials/`.
        let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        if let Some(i) = parts.iter().rposition(|c| c == "materials") {
            if i + 2 < parts.len() {
                item.group = parts[i + 1].clone();
            }
        }
    }

    fn post_load(items: &mut HashMap<MaterialId, Material>) -> anyhow::Result<()> {
        let problems = connection_problems(items);
        if !problems.is_empty() {
            anyhow::bail!("bad material connections:\n  {}", problems.join("\n  "));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MaterialConnections {
    // Shade
    lighter: Option<MaterialId>, // more
    darker: Option<MaterialId>,
    // Wear
    more_worn: Option<MaterialId>,
    less_worn: Option<MaterialId>,
    // Moisture
    wetter: Option<MaterialId>,
    drier: Option<MaterialId>,
    // Decoration
    more_decorated: Option<MaterialId>,
    less_decorated: Option<MaterialId>,
    // Fire: one way only (a burnt house's charring), no reverse link.
    charred: Option<MaterialId>,
}
