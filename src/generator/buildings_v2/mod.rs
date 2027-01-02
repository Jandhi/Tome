pub mod blueprint;
pub mod cellar;
pub mod door_ramp;
pub mod engawa;
pub mod exterior;
pub mod floors;
pub mod footprint;
pub mod foundation;
pub mod frame;
pub mod climate;
pub mod condition;
pub mod furnish;
pub mod pipeline;
pub mod roof;
pub mod rooms;
pub mod seed;
pub mod showcase;
pub mod spec;
pub mod style;
pub mod walls;

pub use pipeline::{BuildCtx, HouseOutput, build_house};
pub use seed::HouseSeed;
pub use self::walls::{TimberPattern, WindowFill};

use serde::{Deserialize, Serialize};

use crate::generator::materials::PaletteId;
use crate::minecraft::Color;
use footprint::SizeClass;
use roof::RoofStyle;
use roof::gable::GablePitch;
use roof::hipped::HippedPitch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingType {
    House,
}

/// Cultural style that drives palette selection, roof/window/floor defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Culture {
    Medieval,
    Desert,
    Japanese,
}

impl Culture {
    /// The climate this culture is drawn from (`climate::select_culture`): the
    /// stand-in for a house's biome when none is known (`--houses`).
    pub fn home_climate(&self) -> climate::Climate {
        match self {
            Culture::Medieval => climate::Climate::Temperate,
            Culture::Desert => climate::Climate::Arid,
            Culture::Japanese => climate::Climate::Tropical,
        }
    }

    /// Default palette ID for this culture.
    pub fn palette_id(&self) -> PaletteId {
        match self {
            Culture::Medieval => "medieval_spruce".into(),
            Culture::Desert => "desert_sandstone".into(),
            Culture::Japanese => "japanese_dark_blackstone".into(),
        }
    }

    /// Curated, harmonious dye palette this culture's buildings draw their
    /// accent colour from. The settlement's `ColorScheme` picks its two town
    /// colours and the manor family colours out of this pool, so the whole town
    /// reads as one coherent colour family. Every colour here must have a
    /// matching `colors:` word entry for this culture in `settlement_names.yaml`
    /// so a town named after its dominant colour can render it.
    pub fn color_pool(&self) -> Vec<Color> {
        match self {
            // Heraldic + earthy: the classic medieval banner colours.
            Culture::Medieval => vec![
                Color::Red, Color::Blue, Color::Green,
                Color::Yellow, Color::White, Color::Black, Color::Brown,
            ],
            // Vermilion / indigo / ink — the traditional Japanese register.
            Culture::Japanese => vec![
                Color::Red, Color::Blue, Color::White,
                Color::Black, Color::Purple, Color::Yellow, Color::Green,
            ],
            // Sun-bleached earth tones for the desert.
            Culture::Desert => vec![
                Color::White, Color::Red, Color::Green,
                Color::Yellow, Color::LightBlue, Color::Black,
            ],
        }
    }

    /// Roof styles to pick from for this culture.
    pub fn roof_styles(&self) -> Vec<RoofStyle> {
        match self {
            Culture::Medieval => vec![
                RoofStyle::Gable(GablePitch::Slab),
                RoofStyle::Gable(GablePitch::Stairs),
                RoofStyle::Gable(GablePitch::Double),
            ],
            Culture::Desert => vec![RoofStyle::Flat],
            Culture::Japanese => vec![
                RoofStyle::Hipped(HippedPitch::Slab),
                RoofStyle::Hipped(HippedPitch::Stairs),
                RoofStyle::Irimoya,
            ],
        }
    }

    /// Roof styles to pick from for this culture *and size*, as a weighted bag —
    /// entries repeat to encode probability, so a caller can pick one uniformly.
    /// Japanese reserves the elaborate irimoya (hip-and-gable) for grander
    /// buildings, so it weights toward Manor/Hall while cottages stay humbly
    /// hipped. Medieval halls and manors lean steep (room for dormers); smaller
    /// medieval homes, and desert, ignore size.
    pub fn roof_styles_for(&self, size_class: SizeClass) -> Vec<RoofStyle> {
        use RoofStyle::{Gable, Hipped, Irimoya};
        use HippedPitch::{Slab, Stairs};
        match self {
            // Hall/Manor: 1/2 double, 1/3 stairs, 1/6 slab.
            Culture::Medieval if matches!(size_class, SizeClass::Hall | SizeClass::Manor) => vec![
                Gable(GablePitch::Double), Gable(GablePitch::Double), Gable(GablePitch::Double),
                Gable(GablePitch::Stairs), Gable(GablePitch::Stairs), Gable(GablePitch::Slab),
            ],
            Culture::Japanese => match size_class {
                // Cottage: hipped only — the humblest roof.
                SizeClass::Cottage => vec![Hipped(Slab), Hipped(Stairs)],
                // House: ~5/6 hipped, ~1/6 irimoya.
                SizeClass::House => vec![
                    Hipped(Slab), Hipped(Stairs), Hipped(Slab),
                    Hipped(Stairs), Hipped(Slab), Irimoya,
                ],
                // Hall: ~1/2 hipped, ~1/2 irimoya.
                SizeClass::Hall => vec![Hipped(Slab), Hipped(Stairs), Irimoya, Irimoya],
                // Manor: ~3/4 irimoya — the grand hip-and-gable roof.
                SizeClass::Manor => vec![Hipped(Stairs), Irimoya, Irimoya, Irimoya],
            },
            _ => self.roof_styles(),
        }
    }

    /// Whether this culture's houses get gable dormers and roof trim unless a
    /// spec says otherwise. Both only take on gable roofs that have room for
    /// them, so in practice it's medieval halls and manors.
    pub fn roof_detail(&self) -> bool {
        matches!(self, Culture::Medieval)
    }

    /// What a house of this culture puts outside its windows unless a spec
    /// says otherwise (`walls::window_details`).
    pub fn window_details(&self) -> walls::WindowDetails {
        use walls::WindowDetails;
        match self {
            Culture::Medieval => WindowDetails::Mix,
            Culture::Desert | Culture::Japanese => WindowDetails::Plain,
        }
    }

    /// Window fill style for this culture.
    pub fn window_fill(&self) -> WindowFill {
        match self {
            Culture::Desert => WindowFill::Open,
            Culture::Japanese => WindowFill::Fence,
            Culture::Medieval => WindowFill::Glass,
        }
    }

    /// Probability (num, denom) that a building of this culture and size is built
    /// as an engawa: a raised veranda wrapping the building (see `engawa`). It's a
    /// Japanese signature reserved for the grand buildings — every Manor gets one,
    /// a minority of Halls do (teahouse/inn variety), and smaller homes never do.
    /// Eligibility (the core rect staying large enough once inset) is enforced in
    /// `engawa::plan_engawa`; this is just the cultural/size taste filter.
    pub fn engawa_chance(&self, size_class: SizeClass) -> (u32, u32) {
        match self {
            Culture::Japanese => match size_class {
                SizeClass::Manor => (1, 1), // always — the elite-home signature
                SizeClass::Hall => (1, 3),  // some — teahouses, inns
                SizeClass::House | SizeClass::Cottage => (0, 1),
            },
            Culture::Medieval | Culture::Desert => (0, 1),
        }
    }

    /// Probability (num, denom) that a multi-floor building of this culture
    /// jetties its upper floor over the ground. Eligibility (shape, plot
    /// bounds, floor count) is enforced at frame generation; this is just the
    /// cultural taste filter. Medieval timber-frame jetties are the iconic
    /// case: every medieval house that can take one gets one.
    pub fn jetty_chance(&self) -> (u32, u32) {
        match self {
            Culture::Medieval => (1, 1),
            Culture::Desert => (0, 1),
            Culture::Japanese => (0, 1),
        }
    }

    /// Roll whether a house jetties its upper floors, on the house seed's own
    /// `jetty` stream (`jetty_chance`). Frame generation still skips it when
    /// the shape, floor count or plot won't take it.
    pub fn roll_jetty(&self, seed: HouseSeed) -> bool {
        let (jn, jd) = self.jetty_chance();
        jd > 0 && seed.stream("jetty").rand_i32_range(0, jd as i32) < jn as i32
    }

    /// Percent chance that each rect (core or wing) is forced square during
    /// footprint generation. Square rects get domed roofs under the flat-roof
    /// (desert) path — see `roof::dome`. Non-desert cultures keep their natural
    /// aspect-ratio distribution (0 = no bias, RNG stream untouched).
    pub fn square_bias(&self) -> i32 {
        match self {
            Culture::Desert => 40,
            _ => 0,
        }
    }
}

/// Per-building context threaded through the pipeline. Bundles culture, size,
/// and any per-building overrides so downstream code can make style decisions
/// without a growing parameter list.
pub struct BuildingContext {
    pub culture: Culture,
    pub size_class: SizeClass,
    pub roof_style: RoofStyle,
    pub window_fill: WindowFill,
    /// Per-building timber override. `None` means `build_house` auto-rolls one
    /// once the frame is known (so it can filter to patterns that actually fit
    /// the longest wall). Set to `Some(...)` to pin a pattern for tests/debug.
    pub timber_pattern: Option<TimberPattern>,
    /// Whether to jetty upper floors over the ground (each upper rect grows by
    /// 1 on each side, where the plot allows). Frame generation enforces the
    /// shape/floor/plot eligibility gates and silently no-ops when ineligible,
    /// so it's safe to set this true unconditionally for testing.
    pub jetty: bool,
    /// Where the jetty may overhang, cell by cell, in place of the plot
    /// bounds: a town house passes the street cells around it, so it jetties
    /// out over its road but never over the house next door. `None` keeps the
    /// plot-bounds rule.
    pub jetty_over: Option<crate::util::HashSet<crate::geometry::Point2D>>,
    /// Build as an engawa: inset the walled footprint by one on every open-air
    /// side, raise it onto a wooden platform, deck the perimeter ring, and skirt
    /// it with a pent roof. `plan_engawa` gates on the inset rects staying large
    /// enough and silently no-ops when ineligible, so it's safe to set true to
    /// request the style; only Japanese buildings honour it (see `build_house`).
    pub engawa: bool,
    /// Show a band of knee wall between the top windows and the eaves (2+ floors,
    /// pitched roofs). See `Frame::knee`.
    pub knee_wall: bool,
    /// Halls and Manors only: a 4-block-high top floor. See `Frame::top_floor_extra`.
    pub tall_top_floor: bool,
    /// How weathered the house's exterior shell is (see `walls::weathering`).
    /// Heavy by default; `None` builds plain blocks.
    pub weathering: walls::Weathering,
    /// How well kept the house is (see `condition`): scales the weathering
    /// and damages the finished house. Aged (no damage) by default.
    pub condition: condition::Condition,
    /// Base wetness for weathering (`climate::Climate::base_wetness`): the
    /// culture's home climate unless the caller knows the biome the house
    /// stands in (a settlement samples it at the footprint).
    pub wetness: f32,
    /// Gable dormers on stair- and double-pitch gable roofs. See `roof::dormer`. On by default per `Culture::roof_detail`.
    pub dormers: bool,
    /// Roof outline (eaves, verges, ridge) in the secondary roof material. Default as `dormers`.
    pub roof_trim: bool,
    /// Shutters, sills, flower boxes and hoods outside the windows
    /// (`walls::window_details`). Default per `Culture::window_details`.
    pub window_details: walls::WindowDetails,
    /// A single back door on the wall opposite the front door, whatever the
    /// house's size (larger houses get one anyway): set by town placement when
    /// the house has a garden behind it. See `walls::place_back_door`.
    pub back_door: bool,
    /// Force the ground-floor Y level (e.g. to match an adjacent road) instead
    /// of deriving it from the terrain under the footprint. `None` = derive.
    pub base_y_override: Option<i32>,
    /// The house's seed: every decision `build_house` makes draws from its own
    /// named stream of it (see `seed`). `None` = `build_house` draws one from
    /// the caller's `BuildCtx::rng` (exactly one draw per house). Callers that
    /// roll decisions before `build_house` (size, footprint, engawa, ...) set
    /// it so those rolls and the build share one seed.
    pub seed: Option<HouseSeed>,
    /// Pinned storeys per footprint rect (same order; `None` entries and a
    /// `None` list are drawn on the `floors` stream as usual). From a house
    /// spec's `footprint[i].floors`.
    pub floors: Option<Vec<Option<u32>>>,
    /// Pinned cellar: `Some(false)` never digs one, `Some(true)` digs one
    /// whenever it fits (the `cellar` stream still makes its roll, unused, so
    /// nothing after it moves). `None` = rolled.
    pub cellar: Option<bool>,
    /// Pinned cellar theme (a `cellar::CELLAR_THEMES` key); `None` = rolled.
    pub cellar_theme: Option<&'static str>,
    /// Pinned room types per footprint rect, bottom floor first, then the
    /// rect's attic room (a house spec's `rooms`). The layout, interior walls
    /// and furniture stay computed; only the types are taken from here.
    pub room_types: Option<Vec<Vec<RoomType>>>,
}

impl BuildingContext {
    /// Create a context with culture defaults for roof and window style.
    /// Timber pattern is left unset (auto-pick during `build_house`).
    /// Jetty is left off; callers wanting it should set the field after.
    pub fn new(culture: Culture, size_class: SizeClass, roof_style: RoofStyle) -> Self {
        Self {
            culture,
            size_class,
            roof_style,
            window_fill: culture.window_fill(),
            timber_pattern: None,
            jetty: false,
            jetty_over: None,
            engawa: false,
            knee_wall: false,
            tall_top_floor: false,
            weathering: walls::Weathering::default(),
            condition: condition::Condition::default(),
            wetness: culture.home_climate().base_wetness(),
            dormers: culture.roof_detail(),
            roof_trim: culture.roof_detail(),
            window_details: culture.window_details(),
            back_door: false,
            base_y_override: None,
            seed: None,
            floors: None,
            cellar: None,
            cellar_theme: None,
            room_types: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomType {
    /// Single-room house: bed, furnace, crafting table, chest.
    Common,
    /// Ground floor main room in multi-room houses: living + kitchen.
    Hearth,
    /// Large living/dining area. Ground floor core in halls.
    GreatRoom,
    /// Sleeping quarters on upper floors.
    Bedroom,
    /// Upper core subdivided into hallway + smaller bedrooms.
    MultiBedroom,
    /// Larger private bedroom in a wing.
    MasterBedroom,
    /// Bookshelves, desk, enchanting table.
    Study,
    /// Chests, barrels — filler for extra rooms.
    Storage,
    /// Long table, chairs, candles. Ground floor.
    Dining,
    /// Cooking: furnaces, smoker, cauldron. Ground floor wing.
    Kitchen,
    /// Food storage: barrels, chests, hay bales. Ground floor wing.
    Pantry,
    /// Bookshelves lining walls, lectern, enchanting table. Upper floor, Manor+.
    Library,
    /// Loom, glazed terracotta, flower pots, colored wool. Upper floor, Manor+.
    Studio,
    /// Armor stands, item frames, anvil. Upper floor, Manor+.
    Armory,
}

/// Optional custom floor style for a room, overriding the default palette floor.
/// The actual blocks placed depend on biome/palette context at placement time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorType {
    /// Kitchen floor — resolved per biome (e.g. glazed terracotta in desert,
    /// stone bricks in temperate climates).
    Kitchen,
}

impl RoomType {
    /// Returns (display name, short label, furniture data key).
    fn metadata(&self) -> (&'static str, &'static str, &'static str) {
        match self {
            RoomType::Common        => ("Common",     "Com", "common"),
            RoomType::Hearth        => ("Hearth",     "Hrt", "hearth"),
            RoomType::GreatRoom     => ("Great Room", "Grt", "great_room"),
            RoomType::Bedroom       => ("Bedroom",    "Bed", "bedroom"),
            RoomType::MultiBedroom  => ("Bedrooms",   "MBd", "multi_bedroom"),
            RoomType::MasterBedroom => ("Master Bed", "Mst", "master_bedroom"),
            RoomType::Study         => ("Study",      "Std", "study"),
            RoomType::Storage       => ("Storage",    "Sto", "storage"),
            RoomType::Dining        => ("Dining",     "Din", "dining"),
            RoomType::Kitchen       => ("Kitchen",    "Kit", "kitchen"),
            RoomType::Pantry        => ("Pantry",     "Pnt", "pantry"),
            RoomType::Library       => ("Library",    "Lib", "library"),
            RoomType::Studio        => ("Studio",     "Art", "studio"),
            RoomType::Armory        => ("Armory",     "Arm", "armory"),
        }
    }

    pub fn name(&self) -> &'static str { self.metadata().0 }

    /// Short label for ASCII diagrams.
    pub fn label(&self) -> &'static str { self.metadata().1 }

    /// Key for looking up furniture data.
    pub fn furniture_key(&self) -> &'static str { self.metadata().2 }
}
