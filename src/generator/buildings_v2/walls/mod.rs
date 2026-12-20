//! Walls: turns a `Frame` into wall segments, then fills, frames, and pierces
//! them. The pipeline runs in two waves around the floors pass — first
//! `build_segments` + `place_doors`, then `place_wall_infill` + `place_frame` +
//! `place_openings` (see the buildings_v2 module docs for ordering).
//!
//! - [`segments`] — segment data types and the frame→segment geometry.
//! - [`openings`] — door/window planning and rendering.
//! - [`infill`] — panel block fill.
//! - [`timber`] — corner posts, crossbeams, and decorative timber.
//! - [`window_details`] — shutters, sills, flower boxes and hoods outside
//!   the windows.
//! - [`weathering`] — repaints the whole exterior shell (foundation, walls,
//!   frame, roof, windows) with weathering-ramp steps, once openings are cut.

#[cfg(test)]
mod test;

mod infill;
mod openings;
mod segments;
mod timber;
mod weathering;
mod window_details;
mod columns;

pub use columns::place_columns;
pub use infill::{WallInfill, place_wall_infill};
pub use openings::{
    WindowFill, boundary_cell_set, place_back_door, place_doors, place_openings, place_terrace_doors, place_windows, slid_open_panel,
};
pub use segments::{
    DoorStyle, Opening, OpeningKind, WallSegment, WallSegments, WindowStyle, build_segments,
    segment_cells,
};
pub use timber::{TimberPattern, place_frame};
pub use window_details::{WindowDetails, place_window_details, plant_window_boxes};
pub use weathering::{CellScore as WeatheringScore, Shown as WeatheringShown, FREESTANDING_EXPOSURE, THRESHOLDS as WEATHERING_THRESHOLDS, Weathering, WeatheringStats, weather_cells, weather_house};
