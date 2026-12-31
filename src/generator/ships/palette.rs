//! Palette seam for ship **components**. Each major component (keel, hull, …) is
//! one material, looked up through a [`ShipPart`] role rather than hardcoded, so it
//! stays swappable (see `docs/plans/ship-builder.md`, "palette-driven blocks").
//! Which palettes a culture's ships roll among is data ([`ShipWoods`], `data/ships.yaml`).

use crate::util::HashMap;

use serde::Deserialize;

use crate::generator::buildings_v2::Culture;
use crate::generator::materials::{MaterialId, MaterialRole, Palette, PaletteId};

use super::additions::{DeckAddition, SizeTier};

/// `data/ships.yaml`: the ship palettes of each culture.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShipWoods {
    palettes: CulturePalettes,
    /// Cultures whose ships spread an awning over the deck.
    awnings: Vec<Culture>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct CulturePalettes {
    medieval: Vec<PaletteId>,
    desert: Vec<PaletteId>,
    japanese: Vec<PaletteId>,
}

impl ShipWoods {
    /// Load the file and check it against the loaded `palettes`, so a typo fails before
    /// anything is generated.
    pub fn load(palettes: &HashMap<PaletteId, Palette>) -> anyhow::Result<Self> {
        let woods: ShipWoods = crate::data::load_yaml("ships.yaml")?;
        for culture in [Culture::Medieval, Culture::Desert, Culture::Japanese] {
            let ids = woods.palettes(culture);
            anyhow::ensure!(!ids.is_empty(), "ships.yaml: no palettes for {culture:?}");
            for id in ids {
                anyhow::ensure!(palettes.contains_key(id), "ships.yaml: {culture:?} names unknown palette {id:?}");
            }
        }
        Ok(woods)
    }

    /// Whether ships in this wood spread an awning.
    pub fn has_awnings(&self, palette: &PaletteId) -> bool {
        self.awnings.iter().any(|&culture| self.palettes(culture).contains(palette))
    }

    /// The palettes a ship of `culture` rolls among.
    pub fn palettes(&self, culture: Culture) -> &[PaletteId] {
        match culture {
            Culture::Medieval => &self.palettes.medieval,
            Culture::Desert => &self.palettes.desert,
            Culture::Japanese => &self.palettes.japanese,
        }
    }
}

/// A major ship component whose material can be reassigned. One entry per
/// component (more added as stages land: `Hull`, `Rudder`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShipPart {
    /// The whole keel (post + flat run + both rakes) — one material.
    Keel,
    /// The hull shell and prow below the waterline.
    LowerHull,
    /// The gunwale of ships without a raised deck (see [`ShipPart::waterline`]).
    Hull,
    /// Edges that outline the sides: the waterline band, the topside ledges, the prow's rim,
    /// the hatch lids and the helm's wheel.
    Trim,
    /// The rudder (blade + fence attachment) — one material.
    Rudder,
    /// The deck floor — one material.
    Deck,
    /// Above-water topsides (additional deck walls and the prow) — one material.
    Topside,
    /// The main railing (bulwark + rail cap) around the top weather deck.
    Railing,
    /// Spars — the bowsprit (and later yards/booms). Drawn with slabs/stairs for a
    /// smooth taper, so this needs a plank wood (a log has no stair/slab variant).
    Spar,
    /// Masts — the vertical keel-stepped poles. A log (vertical axis).
    Mast,
}

impl ShipPart {
    /// The part the hull's top course (just above the water) belongs to: a trim band under the
    /// topsides, or plain hull on Small ships, where it is all that shows of the side.
    pub fn waterline(length: i32) -> ShipPart {
        if SizeTier::from_length(length).has(DeckAddition::AdditionalDeck) { ShipPart::Trim } else { ShipPart::Hull }
    }
}

/// Maps each [`ShipPart`] to a base-palette [`MaterialRole`]. Swap entries here to
/// re-skin a component without touching shape code.
#[derive(Debug, Clone)]
pub struct ShipPalette {
    roles: HashMap<ShipPart, MaterialRole>,
}

impl ShipPalette {
    pub fn new(roles: HashMap<ShipPart, MaterialRole>) -> Self {
        Self { roles }
    }

    /// The mapping every ship palette is written for (see `data/ships.yaml`).
    pub fn default_roles() -> Self {
        Self::new(HashMap::from_iter([
            (ShipPart::Keel, MaterialRole::Accent),
            (ShipPart::LowerHull, MaterialRole::Accent),
            (ShipPart::Hull, MaterialRole::PrimaryWood),
            (ShipPart::Topside, MaterialRole::PrimaryWood),
            (ShipPart::Trim, MaterialRole::SecondaryWood),
            (ShipPart::Rudder, MaterialRole::SecondaryWood),
            (ShipPart::Railing, MaterialRole::SecondaryWood),
            (ShipPart::Spar, MaterialRole::SecondaryWood),
            (ShipPart::Deck, MaterialRole::GroundFloor),
            (ShipPart::Mast, MaterialRole::WoodPillar), // a log (vertical pole)
        ]))
    }

    /// The material `part` is built of in `palette`.
    pub fn material(&self, palette: &Palette, part: ShipPart) -> MaterialId {
        let role = self.role(part);
        palette
            .get_material(role)
            .unwrap_or_else(|| panic!("ship palette {:?} has no {role:?} for {part:?}", palette.id))
            .clone()
    }

    /// The base-palette role a component draws its material from.
    pub fn role(&self, part: ShipPart) -> MaterialRole {
        self.roles.get(&part).copied().unwrap_or(MaterialRole::PrimaryWood)
    }
}
