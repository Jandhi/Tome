use super::*;

fn render_layout(plot: &Plot, layout: &Layout) -> String {
    let min = plot.bounds.min();
    let w = plot.bounds.length();
    let h = plot.bounds.width();
    let mut lines = Vec::new();

    for z in 0..h {
        let mut row = String::new();
        for x in 0..w {
            let world_point = Point2D::new(min.x + x, min.y + z);
            let usable = plot.usable[x as usize][z as usize];

            let in_core = layout.core.contains(world_point);
            let wing_idx = layout.wings.iter().position(|w| w.contains(world_point));

            if in_core {
                row.push('#');
            } else if let Some(idx) = wing_idx {
                let ch = (b'1' + idx as u8) as char;
                row.push(ch);
            } else if usable {
                row.push('.');
            } else {
                row.push('x');
            }
        }
        lines.push(row);
    }

    lines.join("\n")
}

fn render_cores(plot: &Plot, cores: &[Rect2D]) -> String {
    let min = plot.bounds.min();
    let w = plot.bounds.length();
    let h = plot.bounds.width();
    let mut lines = Vec::new();

    for z in 0..h {
        let mut row = String::new();
        for x in 0..w {
            let world_point = Point2D::new(min.x + x, min.y + z);
            let usable = plot.usable[x as usize][z as usize];

            let core_index = cores.iter().position(|c| c.contains(world_point));

            if let Some(idx) = core_index {
                let ch = if idx < 10 {
                    (b'0' + idx as u8) as char
                } else {
                    (b'A' + (idx - 10) as u8) as char
                };
                row.push(ch);
            } else if usable {
                row.push('.');
            } else {
                row.push('x');
            }
        }
        lines.push(row);
    }

    lines.join("\n")
}

#[test]
fn generate_cores_fully_usable() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(29, 29));
    let plot = Plot::fully_usable(bounds);
    let mut rng = RNG::new(42);

    let cores = generate_cores(&mut rng, &plot, &SizeClass::House, 6);

    println!("Generated {} cores for HOUSE:", cores.len());
    for (i, core) in cores.iter().enumerate() {
        println!("  Core {}: origin={:?} size={:?} area={}",
            i, core.origin, core.size, core.area());
    }
    println!("{}", render_cores(&plot, &cores));

    assert!(!cores.is_empty());
    for core in &cores {
        assert!(core.area() >= SizeClass::House.min_side() * SizeClass::House.min_side());
        assert!(core.length() >= SizeClass::House.min_side());
        assert!(core.width() >= SizeClass::House.min_side());
    }
}

#[test]
fn generate_cores_all_size_classes() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(29, 29));
    let plot = Plot::fully_usable(bounds);

    for (name, class) in [
        ("COTTAGE", SizeClass::Cottage),
        ("HOUSE", SizeClass::House),
        ("HALL", SizeClass::Hall),
        ("MANOR", SizeClass::Manor),
    ] {
        let mut rng = RNG::new(42);
        let cores = generate_cores(&mut rng, &plot, &class, 5);

        println!("\n=== {} ===", name);
        for (i, core) in cores.iter().enumerate() {
            println!("  Core {}: {}x{} area={}",
                i, core.length(), core.width(), core.area());
        }
        println!("{}", render_cores(&plot, &cores));

        assert!(!cores.is_empty());
    }
}

#[test]
fn generate_cores_small_plot() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(7, 7));
    let plot = Plot::fully_usable(bounds);
    let mut rng = RNG::new(42);

    let cores = generate_cores(&mut rng, &plot, &SizeClass::Cottage, 5);

    println!("Small plot cores:");
    for (i, core) in cores.iter().enumerate() {
        println!("  Core {}: {}x{} area={}",
            i, core.length(), core.width(), core.area());
    }
    println!("{}", render_cores(&plot, &cores));

    assert!(!cores.is_empty());
}

#[test]
fn generate_cores_with_obstacles() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(24, 24));
    let mut plot = Plot::fully_usable(bounds);

    for x in 0..8 {
        for z in 0..8 {
            plot.usable[x][z] = false;
        }
    }

    let mut rng = RNG::new(99);
    let cores = generate_cores(&mut rng, &plot, &SizeClass::Hall, 5);

    println!("Cores with obstacles:");
    for (i, core) in cores.iter().enumerate() {
        println!("  Core {}: origin={:?} size={:?} area={}",
            i, core.origin, core.size, core.area());
    }
    println!("{}", render_cores(&plot, &cores));

    assert!(!cores.is_empty());
    for core in &cores {
        for point in core.iter() {
            assert!(plot.is_usable(point),
                "Core contains unusable cell at {:?}", point);
        }
    }
}

// --- Wing tests ---

#[test]
fn generate_layouts_house() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(29, 29));
    let plot = Plot::fully_usable(bounds);
    let mut rng = RNG::new(42);

    let result = generate_layouts(&mut rng, &plot, &SizeClass::House, 4, 3, 0).unwrap();
    let layouts = &result.layouts;

    println!("Generated {} HOUSE layouts (target_area={}):", layouts.len(), result.target_area);
    for (i, layout) in layouts.iter().enumerate() {
        let score = score_layout(layout, result.target_area, &result.candidate);
        println!("\n--- Layout {} --- core: {}x{} wings: {} total_area: {} score: {:.3}",
            i, layout.core.length(), layout.core.width(),
            layout.wings.len(), layout.total_area(), score);
        for (j, wing) in layout.wings.iter().enumerate() {
            println!("  Wing {}: {}x{} area={}", j, wing.length(), wing.width(), wing.area());
        }
        println!("{}", render_layout(&plot, layout));
    }

    assert!(!layouts.is_empty());
    let with_wings = layouts.iter().filter(|l| !l.wings.is_empty()).count();
    println!("\n{} of {} layouts have wings", with_wings, layouts.len());
}

#[test]
fn generate_layouts_hall() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(29, 29));
    let plot = Plot::fully_usable(bounds);
    let mut rng = RNG::new(77);

    let result = generate_layouts(&mut rng, &plot, &SizeClass::Hall, 4, 3, 0).unwrap();
    let layouts = &result.layouts;

    println!("Generated {} TOWNHOUSE layouts (target_area={}):", layouts.len(), result.target_area);
    for (i, layout) in layouts.iter().enumerate() {
        let score = score_layout(layout, result.target_area, &result.candidate);
        println!("\n--- Layout {} --- core: {}x{} wings: {} total_area: {} score: {:.3}",
            i, layout.core.length(), layout.core.width(),
            layout.wings.len(), layout.total_area(), score);
        println!("{}", render_layout(&plot, layout));
    }

    assert!(!layouts.is_empty());
}

#[test]
fn generate_layouts_manor() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(29, 29));
    let plot = Plot::fully_usable(bounds);
    let mut rng = RNG::new(123);

    let result = generate_layouts(&mut rng, &plot, &SizeClass::Manor, 3, 4, 0).unwrap();
    let layouts = &result.layouts;

    println!("Generated {} MANOR layouts (target_area={}):", layouts.len(), result.target_area);
    for (i, layout) in layouts.iter().enumerate() {
        let score = score_layout(layout, result.target_area, &result.candidate);
        println!("\n--- Layout {} --- core: {}x{} wings: {} total_area: {} score: {:.3}",
            i, layout.core.length(), layout.core.width(),
            layout.wings.len(), layout.total_area(), score);
        println!("{}", render_layout(&plot, layout));
    }

    assert!(!layouts.is_empty());
}

#[test]
fn generate_layouts_cottage() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(14, 14));
    let plot = Plot::fully_usable(bounds);
    let mut rng = RNG::new(42);

    let result = generate_layouts(&mut rng, &plot, &SizeClass::Cottage, 5, 3, 0).unwrap();
    let layouts = &result.layouts;

    println!("Generated {} COTTAGE layouts:", layouts.len());
    for (i, layout) in layouts.iter().enumerate() {
        println!("  Layout {}: {}x{} area={} wings={}",
            i, layout.core.length(), layout.core.width(),
            layout.total_area(), layout.wings.len());
    }

    assert!(!layouts.is_empty());
    for layout in layouts {
        assert!(layout.wings.len() <= 1, "Cottages should have at most 1 wing");
    }
}

#[test]
fn generate_layouts_with_obstacles() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(29, 29));
    let mut plot = Plot::fully_usable(bounds);

    // Lake in top-right
    for x in 20..30 {
        for z in 0..8 {
            plot.usable[x][z] = false;
        }
    }

    let mut rng = RNG::new(55);
    let result = generate_layouts(&mut rng, &plot, &SizeClass::Hall, 4, 3, 0).unwrap();
    let layouts = &result.layouts;

    println!("Layouts with obstacles:");
    for (i, layout) in layouts.iter().enumerate() {
        println!("\n--- Layout {} --- wings: {} total_area: {}",
            i, layout.wings.len(), layout.total_area());
        println!("{}", render_layout(&plot, layout));
    }

    // Verify nothing overlaps obstacles
    for layout in layouts {
        for rect in layout.rects() {
            for point in rect.iter() {
                assert!(plot.is_usable(point),
                    "Layout rect contains unusable cell at {:?}", point);
            }
        }
    }
}

#[test]
fn select_layout_prefers_better_scores() {
    let bounds = Rect2D::from_points(Point2D::new(0, 0), Point2D::new(29, 29));
    let plot = Plot::fully_usable(bounds);
    let mut rng = RNG::new(42);

    let result = generate_layouts(&mut rng, &plot, &SizeClass::Hall, 6, 4, 0).unwrap();

    // Print all scores
    println!("All layout scores (target_area={}):", result.target_area);
    for (i, layout) in result.layouts.iter().enumerate() {
        let score = score_layout(layout, result.target_area, &result.candidate);
        println!("  Layout {}: area={} score={:.3}", i, layout.total_area(), score);
    }

    // Select 20 times, verify we get results and they tend toward higher scores
    let mut selected_scores = Vec::new();
    for seed in 0..20 {
        let mut select_rng = RNG::new(seed);
        let selected = select_layout(&mut select_rng, &result.layouts, result.target_area, &result.candidate, SizeClass::Hall.min_side() * SizeClass::Hall.min_side()).unwrap();
        let score = score_layout(&selected, result.target_area, &result.candidate);
        selected_scores.push(score);
    }

    let avg_selected: f32 = selected_scores.iter().sum::<f32>() / selected_scores.len() as f32;
    let all_scores: Vec<f32> = result.layouts.iter()
        .map(|l| score_layout(l, result.target_area, &result.candidate))
        .collect();
    let avg_all: f32 = all_scores.iter().sum::<f32>() / all_scores.len() as f32;

    println!("\nAvg score of all layouts: {:.3}", avg_all);
    println!("Avg score of selected:   {:.3}", avg_selected);

    // Selected average should be at least as good as overall average
    assert!(avg_selected >= avg_all * 0.9,
        "Selection should bias toward better layouts");
}
