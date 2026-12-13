//! `--lab [port]`: the palette lab, a local web page for trying house looks.
//! Pick a culture, then a style and/or the base (walls), wood, stone, roof and
//! accent palettes, a roof shape, size, weathering and condition; the server
//! turns the picks into a house spec (`buildings_v2::spec`), builds it with the
//! `--houses` showcase in-process and sends back its renders. Every render keeps
//! its own folder (`output/houses/spec-lab_<n>/`), so earlier ones stay
//! comparable. Data files are reloaded on every render: edit a palette or
//! material JSON and render again.
//!
//! Each culture only offers the palettes its style catalog uses (desert gets the
//! sandstones); the page's "all palettes" switch lists every palette file.
//! Needs the `visualizer` feature (axum):
//! `cargo run --profile fast --features visualizer -- --lab`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::extract::{Path as UrlPath, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::generator::buildings_v2::showcase::{run_showcase, ShowcaseOptions, SizeSpec};
use crate::generator::buildings_v2::spec::style_key;
use crate::generator::buildings_v2::Culture;
use crate::outputs::Outputs;

const PAGE: &str = include_str!("lab.html");
const CULTURES: [(Culture, &str); 3] =
    [(Culture::Medieval, "medieval"), (Culture::Japanese, "japanese"), (Culture::Desert, "desert")];
const SPEC_DIR: &str = "output/lab";

struct Lab {
    next: AtomicU32,
    /// One build at a time: the showcase writes files and logs as it goes.
    busy: tokio::sync::Mutex<()>,
}

pub async fn run_lab(port: u16) -> anyhow::Result<()> {
    let lab = Arc::new(Lab { next: AtomicU32::new(first_free_id()), busy: tokio::sync::Mutex::new(()) });
    let app = Router::new()
        .route("/", get(|| async { Html(PAGE) }))
        .route("/api/options", get(options))
        .route("/api/render", post(render))
        .route("/api/img/{id}/{file}", get(image))
        .with_state(lab);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("Palette lab at http://localhost:{port}  (Ctrl+C to stop)");
    axum::serve(listener, app).await?;
    Ok(())
}

/// The first render id with no folder yet, so a restarted lab keeps the old ones.
fn first_free_id() -> u32 {
    (1..).find(|n| !Path::new(&format!("output/houses/spec-lab_{n}")).exists()).unwrap_or(1)
}

/// Palette files by kind, from their folder under `data/palettes/`: a
/// culture's own folder holds base palettes (its `roof/` subfolder roofs),
/// `wood/`, `stone/`, `roofs/` and `accents/` the rest.
fn palette_files() -> BTreeMap<&'static str, BTreeSet<String>> {
    let mut out: BTreeMap<&'static str, BTreeSet<String>> = BTreeMap::new();
    let root = Path::new("data/palettes");
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let rel: Vec<String> = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let kind = match rel.first().map(String::as_str) {
                Some("wood") => "wood",
                Some("stone") => "stone",
                Some("roofs") => "roof",
                Some("accents") => "accent",
                Some("medieval" | "japanese" | "desert") if rel.len() > 2 && rel[1] == "roof" => "roof",
                Some("medieval" | "japanese" | "desert") if rel.len() == 2 => "base",
                _ => continue,
            };
            let id = std::fs::read_to_string(&p)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string));
            if let Some(id) = id {
                out.entry(kind).or_default().insert(id);
            }
        }
    }
    out
}

async fn options() -> Json<Value> {
    let mut cultures = serde_json::Map::new();
    for (culture, key) in CULTURES {
        let catalog = culture.style_catalog();
        let mut pools: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        pools.entry("base").or_default().insert(culture.palette_id().into());
        let mut styles = Vec::new();
        for s in &catalog {
            let ids = |v: &Vec<crate::generator::materials::PaletteId>| v.iter().map(|p| p.clone().into()).collect::<Vec<String>>();
            pools.entry("base").or_default().insert(s.base.clone().into());
            for (kind, list) in [("wood", ids(&s.woods)), ("stone", ids(&s.stones)), ("roof", ids(&s.roofs)), ("accent", ids(&s.accents))] {
                pools.entry(kind).or_default().extend(list);
            }
            styles.push(json!({
                "key": style_key(s.name),
                "name": s.name,
                "rare": s.rare,
                "base": Into::<String>::into(s.base.clone()),
                "wood": ids(&s.woods),
                "stone": ids(&s.stones),
                "roof": ids(&s.roofs),
                "accent": ids(&s.accents),
            }));
        }
        let roofs: &[&str] = match culture {
            Culture::Medieval => &["gable:slab", "gable:stairs", "gable:stepped", "gable:double", "gable:stepped_double"],
            Culture::Japanese => &["irimoya", "hipped:slab", "hipped:stairs"],
            Culture::Desert => &["flat"],
        };
        cultures.insert(key.into(), json!({ "styles": styles, "palettes": pools, "roofs": roofs }));
    }
    Json(json!({
        "cultures": cultures,
        "all_palettes": palette_files(),
        "all_roofs": ["gable:slab", "gable:stairs", "gable:stepped", "gable:double", "gable:stepped_double", "hipped:slab", "hipped:stairs", "irimoya", "flat"],
        "sizes": ["cottage", "house", "hall", "manor"],
        "weathering": ["none", "light", "heavy"],
        "conditions": ["new", "aged", "decrepit", "ruin"],
        "roof_gradients": ["none", "courses", "bands"],
    }))
}

/// The page's picks; an absent or empty field stays open (the generator draws it).
#[derive(Debug, Deserialize)]
struct Picks {
    culture: String,
    seed: i64,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    wood: Option<String>,
    #[serde(default)]
    stone: Option<String>,
    #[serde(default)]
    roof: Option<String>,
    #[serde(default)]
    accent: Option<String>,
    #[serde(default)]
    roof_shape: Option<String>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    weathering: Option<String>,
    #[serde(default)]
    condition: Option<String>,
    #[serde(default)]
    roof_gradient: Option<String>,
    #[serde(default)]
    roof_weathering: bool,
    #[serde(default)]
    roof_trim: bool,
}

#[derive(Serialize)]
struct Rendered {
    id: u32,
    images: Vec<String>,
    /// The resolved spec: every open pick as it was drawn.
    spec: String,
    seconds: f32,
}

/// The picks as house-spec YAML.
fn spec_yaml(p: &Picks) -> anyhow::Result<String> {
    let set = |v: &Option<String>| v.as_deref().filter(|s| !s.is_empty()).map(str::to_string);
    let mut spec = serde_yaml::Mapping::new();
    let mut put = |k: &str, v: serde_yaml::Value| {
        spec.insert(k.into(), v);
    };
    put("seed", p.seed.into());
    put("culture", p.culture.clone().into());
    let mut palette = serde_yaml::Mapping::new();
    for (k, v) in [("style", &p.style), ("base", &p.base), ("wood", &p.wood), ("stone", &p.stone), ("roof", &p.roof), ("accent", &p.accent)] {
        if let Some(v) = set(v) {
            palette.insert(k.into(), v.into());
        }
    }
    if !palette.is_empty() {
        put("palette", palette.into());
    }
    if let Some(r) = set(&p.roof_shape) {
        let value = match r.split_once(':') {
            Some((shape, pitch)) => {
                let mut m = serde_yaml::Mapping::new();
                m.insert(shape.into(), pitch.into());
                m.into()
            }
            None => r.into(),
        };
        put("roof", value);
    }
    if p.roof_weathering {
        put("roof_weathering", true.into());
    }
    if p.roof_trim {
        put("roof_trim", true.into());
    }
    for (k, v) in [("size", &p.size), ("weathering", &p.weathering), ("condition", &p.condition), ("roof_gradient", &p.roof_gradient)] {
        if let Some(v) = set(v) {
            put(k, v.into());
        }
    }
    Ok(serde_yaml::to_string(&spec)?)
}

fn culture_of(key: &str) -> anyhow::Result<Culture> {
    CULTURES.iter().find(|(_, k)| *k == key).map(|(c, _)| *c).ok_or_else(|| anyhow::anyhow!("unknown culture {key}"))
}

async fn render(State(lab): State<Arc<Lab>>, Json(picks): Json<Picks>) -> Response {
    let _guard = lab.busy.lock().await;
    let id = lab.next.fetch_add(1, Ordering::SeqCst);
    let t = std::time::Instant::now();
    let result = tokio::task::spawn_blocking(move || build(id, picks)).await;
    match result {
        Ok(Ok((images, spec))) => Json(Rendered { id, images, spec, seconds: t.elapsed().as_secs_f32() }).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, format!("{e:#}")).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("build panicked: {e}")).into_response(),
    }
}

/// Write the spec, build it with the showcase and list its renders.
fn build(id: u32, picks: Picks) -> anyhow::Result<(Vec<String>, String)> {
    let culture = culture_of(&picks.culture)?;
    std::fs::create_dir_all(SPEC_DIR)?;
    let spec_path = PathBuf::from(SPEC_DIR).join(format!("lab_{id}.yaml"));
    std::fs::write(&spec_path, spec_yaml(&picks)?)?;
    let opts = ShowcaseOptions {
        culture,
        seed: picks.seed,
        count: 1,
        size: SizeSpec::Mixed,
        jetty: false,
        knee_wall: false,
        tall_top: false,
        weathering: None,
        condition: None,
        variants: false,
        live: false,
        px: 16,
        rects: None,
        lighting: None,
        specs: vec![spec_path],
        out: Outputs::houses_default(),
    };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let dir = rt.block_on(run_showcase(&opts))?;
    let mut images: Vec<String> = std::fs::read_dir(&dir)?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(&format!("lab_{id}_00_")) && n.ends_with(".png"))
        .collect();
    images.sort();
    let spec = std::fs::read_to_string(dir.join(format!("lab_{id}_00.spec.yaml"))).unwrap_or_default();
    Ok((images, spec))
}

async fn image(UrlPath((id, file)): UrlPath<(u32, String)>) -> Response {
    if file.contains("..") || file.contains('/') || file.contains('\\') {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match std::fs::read(Path::new(&format!("output/houses/spec-lab_{id}")).join(&file)) {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "max-age=86400")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
