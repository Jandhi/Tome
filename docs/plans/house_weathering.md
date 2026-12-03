# House weathering gradients

Status (2026-11-29):
- **Phase 1 done:** connection fixes, load-time validation, ramps, and the
  `--ramps` swatch check.
- **Phase 2 built:** the whole exterior shell. **On by default, heavy**
  (since 2026-11-29, after the look was reviewed on desert, medieval,
  lakeside and swamp towns); `--weathering none` turns it off. Each house
  and garden wall rolls its own age between 0.75× and 1× its level's
  (`house_age`), so neighbours differ. This also covers the foundation, and the roof's
  baseline patches (roof-specific drips are still phase 3).
- **Phases 3–5 to come.**

### As built (phase 2)

`walls/weathering.rs` (`weather_house`) differs from the plan below in these
ways:

- **It weathers the whole exterior shell, not just the wall fill.** The
  pipeline records every cell placed by the foundation (inside the footprint
  only, since it also levels the ground around), wall fill, frame, roof, engawa
  and openings. Once openings are cut, the pass scores every one of them.
  - It reads each block back as placed (`Editor::placed_block`), finds its
    material and form, and swaps it for a ramp step in the same form, keeping
    its state: a stair stays a stair facing the same way.
  - A step without that form is skipped for a lower one. For example,
    stone-brick stairs skip the cracked step (no cracked stairs) and change
    only from the weathered level up, to tuff-brick stairs.
  - Only the foundation's edge columns count: the course lies under the
    whole footprint, and the ground floor sits on its inner cells (indoor
    floors weathered until a review caught it).
  - Doors (two blocks), signs and shelves are never swapped.
  - Blocks with no ramp (glass, logs, wool trim) are scored but keep their
    look.
- **Two scores per block: wear and wetness** (split 2026-11-29). They used
  to be mixed in one grime score, which put moss on the wear ramps, so dry
  desert foundations grew moss.
  - **Wear** (`0..=1`, walks `more_worn`: cracks, grime, stains). The same in
    every climate. It sums:
    - **baseline:** low-frequency Perlin noise over the whole house, at most
      0.48. On its own it crosses the first threshold only in its strongest
      patches, so tall open walls and roofs get patches of their own;
    - **drip:** every window adds 0.33 under its sill (dirt streaking). The
      drip fades over 2–3 rows, has a soft edge two columns either side, and
      runs on into the foundation;
    - **edge:** 0.12 next to wall ends and openings.
  - **Wetness** (signed, `-1..=1`). Above the thresholds it walks `wetter`
    (moss); below the negative thresholds it walks `drier` (sun-bleaching). It
    sums:
    - the house's **base wetness**, from the biome under the house:
      `Climate::base_wetness` is arid −0.2, temperate 0, boreal +0.05, water
      +0.1, tropical +0.15. A settlement samples the biome at each house's
      footprint center; `--houses` uses the culture's home climate;
    - **water nearby:** up to +0.35 at the water's edge, fading as
      `(1 − d/32)²` to nothing 32 blocks away. It's per block, from
      `World::water_distance`, a breadth-first distance from every water
      column, computed on first use and rebuilt after the town's terraform
      drains water, so a drained town site reads as dry ground. It adds to the
      base, so it also scales the damp. On the lakeside fixture (seed 3,
      medieval, heavy) mossy blocks rise from 222 to 272, all of the extra
      within about 30 blocks of the shore, most of it 8–15 blocks out;
    - its own Perlin noise (±0.45 × noise). It's stretched to run wider than
      tall (`WET_Y_STRETCH`), so dry patches don't become storey-high stripes;
    - **damp:** up to 0.4 at the base, along some stretches of a wall only;
    - 0.75 × the drip. Damp and the drip's wet share are both scaled by
      the climate, `1 + 3 × base` (0.4× arid, 1.45× tropical), so an arid
      base barely gets damp;
    - minus up to 0.12 for height up the house, and 0.06 for open sky.
  - Drip and edge alone stay under the first threshold, so they only tip a
    cell over where the noise beneath is already raised: every window gets
    its drip, but how far it shows depends on that noise. Rising damp in a
    damp climate or by water can carry a wall's base to the first wet level
    by itself.
- **Thresholds are 0.38, 0.6 and 0.75**, giving four levels: clean, worn,
  weathered, and a rare deep level. Only ramps of four or more steps would
  show the deep level, and none has one now: shorter ramps keep their last
  step there. Desert sandstone briefly ended in stripped oak, but that link
  (birch → oak) also reached birch-framed houses' timber posts, so it was
  dropped.
- **Precedence:** wear, wet and dry levels are smoothed separately. At a
  cell, wet wins if the material has a `wetter` chain, then wear, then dry.
  Wet and dry take one step per level, so a two-step chain shows from the
  first level.
- **Moisture links in the data:**
  - wet: stone bricks → mossy stone bricks; cobblestone and stone → mossy
    cobblestone;
  - dry: smooth sandstone → bone block; plain and cut sandstone → smooth
    sandstone.

  Moss left the wear ramps, which are now stone bricks → cracked → tuff
  bricks and cobblestone → tuff. So an arid house's terrain-stone foundation
  wears but rarely grows moss, and a jungle house grows more.
- **Garden walls** (`open_space::garden`, since master's garden stack) go
  through the same pass instead of mixing in mossy cobblestone by noise.
  - The YAML gives each course a single block, and the wall's recorded cells
    go to `walls::weather_cells` with the town's level and the biome at the
    wall.
  - Damp is measured from each column's own foot.
  - The wall adds `FREESTANDING_EXPOSURE` (0.15) to wear and wetness: no
    eaves, so rain reaches both faces and the top.
  - The noise is seeded per garden, so nothing else in the town draws
    differently.
  - Seed 7 on the savanna fixture, heavy: medieval walls change about 7% of
    their blocks (cracked piers, moss at the foot); desert walls about 16%
    (worn, some bleached, no moss).
- **Measured on `heavy`** in the property test (40 houses per culture): wear
  is about 87% clean, 12% worn and under 1% weathered or deeper.
- **Levels and ramps.** A two-step wear ramp only takes its weathered step
  from the weathered level up, so it stays rare.
- **Smoothing runs over the shell's 3D neighbours.**
  - No cell sits more than one level above a neighbour; the skip pass only
    lowers.
  - "Lone" cells are peaks and pits (every neighbour higher, or every one
    lower). A middle level between a lower and a higher neighbour is a
    gradient step, not a speck.
  - The skip and despeckle passes alternate until both are stable.
- **Pattern counts** (`WeatheringStats`) per house are in `HouseOutput` and
  `houses.json`:
  - cells per wear level;
  - skips and lone cells, over the wear, wet and dry levels;
  - blocks changed, bleached and gone damp.

  `pipeline_invariants_property_test_weathering` asserts no skips, no lone
  cells, at least 65% clean and at most 15% darkest for every culture.
- **Heat maps:** `--houses --weathering <level>` also writes
  `<house>_heat_iso_{se,nw}.png`, `<house>_heat_elev_<side>.png` and a
  `<house>_heat.png` sheet (each real iso view beside its heat view); town
  runs with `--out +closeups` write the same per house. Every shell block is
  recoloured by the smoothed level the pass applied there, by the same rule
  it swaps blocks with:
  - wear: orange, red, purple;
  - wet: cyan, then blue;
  - dry: light grey, then white;
  - clean: green, lime, yellow, by how close its raw wear came to the first
    threshold.

  Glass becomes stained glass of the colour, so windows still read.
- **Levels:** the `weathering: none | light | heavy` spec field, and
  `--weathering <level>` for `--houses` and town runs; heavy when open.
  With `none`, houses are block-for-block identical to before weathering
  existed (checked for all three cultures).

## Problem

Houses read flat. Every wall panel is one material, so a facade is a single
value with the timber frame drawn on top. Gradients would add depth, but the
existing gradient code isn't used by any house, because what it produced didn't
look good.

## What good gradients look like

From the ArdaCraft gradient guide, the Conquest Reforged gradient guide and
Palettinator's survival-gradients article:

1. **Pattern, not splatter.** Randomly scattered blocks are the thing every
   guide warns against first. Weathering comes in *structured* shapes:
   - **drips** that run down from where water lands;
   - **clusters**: a few blobs of different sizes that never line up in rows or
     columns and get darker toward the middle.
2. **No skipped steps.** Neighbouring blocks are at most one palette step apart.
   Light touching dark is what makes a gradient look "blocky". Skipping a step
   is allowed only as a rare accent (a drip stain under a window).
3. **Choose blocks by value first, then colour, then texture.** Adjacent steps
   should be close in brightness.
4. **A short palette.** 3–4 steps for a house. Palettinator's working ratio is
   roughly **50 % main / 33 % support / 17 % accent**: the main block stays the
   quiet majority and the darkest step is the smallest.
5. **Weather where it would really happen:** at the base (splash and rising
   damp), at corners, around and especially *under* windows and doors, where
   wall angles meet, and on roofs along the path rain takes (eaves, valleys).
6. **Gradients show form.** A drip that changes with wall depth (jetty
   overhangs, plinths) is what makes depth readable on a flat face. Clusters
   don't do this; drips do.
7. **Keep diagonals rare.** A few staggered diagonal edges add life; many of
   them read as splatter again.
8. **The street matters more than any one house.** A heavily weathered house
   next to a clean one gives the eye room to rest. Not every house should be
   equally busy.

## Why the current system doesn't get there

`src/generator/materials/` has `Gradient` / `PerlinSettings` (gradient.rs),
`Placer` with shade/wear/moisture/decoration functions (placer.rs), and
`map_features`, which walks a material's `connections` chain (feature.rs).

- **Nothing calls it.** No production code sets a feature function, so every
  block gets the neutral 0.5, which means the base material.
- **The wood chains point at ids that don't exist.** They use `spruce_plank`,
  `oak_plank`, `birch_plank` and `dark_oak_plank` instead of `*_planks`. Today
  this is harmless only because 0.5 never leaves the base: `more()`/`less()`
  push the missing id and `Material::place_block` then hits
  `materials.get(&material).unwrap()`, so **turning gradients on as-is would
  panic**. The acacia, jungle and mangrove links also don't agree in both
  directions.
- **The steps are too big or change hue.** `stone_bricks → deepslate_bricks →
  polished_blackstone_bricks` jumps from light to near-black in two steps.
  `sandstone → red_sandstone` is a hue change, not a value step.
- **Splatter by construction.** `PerlinSettings::get` applies `base_frequency`
  twice and lerps Perlin's −1..1 output into a 0..1 value without rescaling.
  Each block then snaps to a material on its own value: high-frequency noise
  plus per-block snapping is exactly the splatter pattern.
- **Laid out by world axes, not by the building.** `Gradient` ramps along world
  X/Y/Z. Weathering follows the house's structure: base, corners, openings,
  eaves.

## Design

### 1. Ramps (data)

A **ramp** is a short list of materials, ordered clean → weathered, all close in
value. Ramps reuse the existing `connections` schema. Each material's
`more_worn` link points to the next step, so a ramp is the base followed by its
`more_worn` chain. There is no new file format, and `Placer`'s wear axis
already reads that link. The shade (lighter/darker) chains stay as they are for
other uses.

New material JSON files are needed for the in-between blocks (mossy and cracked
variants, calcite, tuff, and so on). **Form gaps:** cracked blocks have no stair
or slab, so a ramp step is skipped for a form it can't express. The ramp stops
at the last step that `has_form` that form, which matters for roofs.

Ramps in the data, measured with `--ramps` (OKLab lightness `L`; `dE` is the
distance from the previous step, flagged above 0.10 as too big and below 0.03
as too faint to see).

The first set (phase 1) kept every step small, but at house scale most of its
steps were invisible: wool to calcite was dE .037, stone bricks to cracked
.014, the blackstone roof steps .020 and .008, and sandstone .023 and .009.
Weathered houses looked almost plain. These were re-picked (2026-11-29) for
steps of about 0.04–0.09, checked by eye on the swatches with
`--blocks "a,b,c;..."`:

| Base (palette role) | Ramp | L per step | Notes |
|---|---|---|---|
| `white_wool` (medieval `primary_wall`) | white_wool → white_concrete → diorite | .942 → .869 → .795 | dE .073, .074. Diorite's speckle reads as grimy plaster; polished diorite's tile grid read as tiles. Calcite (.906) was too close to wool. |
| `white_concrete` (Japanese plaster) | white_concrete → diorite | .869 → .795 | dE .074. Concrete powder is out: it falls under gravity, which rules it out above windows. |
| `stone_bricks` (medieval ground storey) | stone_bricks → mossy_stone_bricks → tuff_bricks | .579 → .567 → .505 | The moss step is dE .028 by mean, but shows by its green patches. Tuff bricks read as damp, darkened brick. Cracked bricks are invisible at house scale. |
| `cobblestone` (base course) | cobblestone → mossy_cobblestone → tuff | .596 → .553 → .531 | Moss block (dE .075) was too loud a green for a foundation. |
| `smooth_sandstone` (desert) | smooth_sandstone → sandstone → stripped_birch_log | .873 → .842 → .762 | dE .032, .082. The log's vertical grain reads as streaks: warmer and darker, the first desert step that looks like staining. No moss: it's dry. Bleaching goes the other way: `drier` → bone_block (.910, dE .079). |
| `polished_blackstone_bricks` (medieval roofs, Japanese stone) | polished_blackstone_bricks → deepslate_tiles → cobbled_deepslate | .295 → .335 → .421 | dE .043, .086. A dark roof weathers lighter and greyer, like sun-bleaching. Both steps have stairs and slabs, so roofs actually change; the old cracked step had neither. |
| `deepslate_bricks` | deepslate_bricks → cracked_deepslate_bricks | .396 → .373 | Still faint; no palette uses it as a base. |
| planks, logs, mangrove roofs | none | | Vanilla has no plank between neighbours: oak (.626) to spruce (.471) is dE .155. Japanese houses, mostly wood outside, barely change. |

Ramps may merge (`white_wool` and `white_concrete` both end at diorite), so
`less_worn` reverse links are left out. Validation allows a missing reverse,
but not one pointing elsewhere.

### 2. Weathering field (per surface)

A field `w(p) ∈ [0, 1]` for every wall cell, computed from the building rather
than the world:

```
base   = clamp(1 - h / B, 0, 1)                h = height above foundation top, B ≈ 3
edge   = 0.6 · clamp(1 - d / E, 0, 1)          d = cells to the nearest corner or opening edge, E ≈ 2
drip   = 0.8 · (1 - k / L)                     only under a window, k = rows below the sill,
                                               L = 2..3 rolled per window, width narrowing as it falls
blob   = smoothstep(0.55, 0.80, fbm(x, y, z))  low frequency (~1/6 blocks), world coords
w      = age · (1 - (1-base)(1-edge)(1-drip)(1-blob))
```

- The **soft union** `1 - Π(1 - t)` lets terms stack without clipping.
- **Noise uses world coordinates**, so blobs flow continuously round corners.
  The structural terms use the wall's own coordinates.
- **`age` (0..1) per house** comes from its seed, so some houses on a street are
  clean and some weathered (principle 8). Manors and halls could skew cleaner.

### 3. Quantise without splatter

1. Map `w` to a step index with thresholds chosen so a typical house comes out
   at about 50/33/17 (tuned with the metrics below).
2. Add a small jitter to `w` before thresholding (±0.04 from a position hash) so
   boundaries look ragged instead of straight. The jitter is smaller than a step
   width, so it can never cause a skip on its own.
3. **No-skip pass:** on each wall's 2D grid of step indices, repeat until
   stable: clamp any cell more than one step above a neighbour to neighbour + 1.
   Under-window drip cells are exempt (allowed accent, principle 2).
4. **Despeckle:** a cell whose four in-plane neighbours all share one other step
   takes that step. This removes lone blocks, the core of splatter.

This needs `fill_segment` (walls/infill.rs) to build the grid first and place
after, instead of placing as it goes. It then places `ramp[step]` directly
through the material, so `map_features`' float mapping is out of the path.

### 4. Where it applies

| Surface | Terms | Phase |
|---|---|---|
| Wall infill (`Solid`, `StoneBase`; the panels of `TimberPanels`) | base, edge, drip, blob | 2 |
| Foundation course | base (strong), blob | 2 |
| Timber frame, posts, trim | none: they stay crisp and carry the structure | – |
| Roofs | drip down the slope (more toward eaves and valleys), clean ridge, moss near eaves in wet cultures, more on the shaded (north) side | 3 |
| Openings | cracked step around frames; light edge around arches | 4 |

**Culture:** wet cultures (Japanese, temperate medieval) let the base and roof
terms reach the mossy steps; desert stops before moss and leans on edges and
blobs (sun-bleached and chipped rather than damp). This reads off the palette
`tags` (`wet` / `dry`).

**House spec:** a new open field `weathering: none | light | heavy` (or a
number) sets `age`, so the spec pipeline can pin it and `--houses --spec` can
sweep it.

### 5. Verification

- **Ramp swatch check.** Add a `--furniture`-style CLI or test that renders each
  ramp as a strip from the client-jar textures (`render/assets.rs`) and prints
  each step's mean luminance (OKLab L) and hue. It flags non-monotone steps,
  steps larger than about 0.08 L, and hue jumps. This replaces eyeballing ramps
  in-game.
- **Pattern metrics,** per house, into `houses.json` / `metrics.json`:
  - step distribution (target ≈ 50/33/17);
  - skip adjacencies (must be 0 outside drip accents);
  - isolated cells (cells unlike all four neighbours; should be near 0).

  These become an invariant in `pipeline_invariants_property_test`.
- **Visual:** `--houses` per culture with `weathering: none` vs `heavy` side by
  side (iso corners and elevations), and a `--compare` of a town before and
  after. Off by default until the side-by-side is approved, since this changes
  every facade.

## Phases (one PR each)

1. **Data hygiene + swatch tool.** Fix the broken connection ids. Validate every
   connection at load, so a missing id is an error and not a silent `unwrap`
   later. Add the new materials and `more_worn` ramps. Add the ramp swatch
   check.
2. **Walls and foundation.** Weathering field, quantiser, no-skip and despeckle
   passes, infill and foundation wiring, `weathering` spec field, metrics and
   invariant. Off by default; before/after pictures in the PR.
3. **Roofs.** Slope drip, eave moss, form-aware ramps for stairs and slabs.
4. **Openings.** Cracked edges, under-window stains tuned, light edges around
   arches.
5. **Culture tuning and default on.**

## Open questions

- **Medieval plaster ramp.** `white_wool` is the most visible wall in the
  medieval town. Is calcite → diorite the right direction, or should medieval
  plaster weather warmer (toward white terracotta or stripped birch)?
- **Retire `Gradient` / `PerlinSettings`,** or fix them and keep them for
  terrain? Nothing in houses would use them after phase 2.
- **Is per-house `age` enough for street cohesion,** or should a district-level
  pass alternate busy and plain houses explicitly?
