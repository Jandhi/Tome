# House weathering gradients

Status (2026-11-28):
- **Phase 1 done:** connection fixes, load-time validation, ramps, and the
  `--ramps` swatch check.
- **Phase 2 built:** walls only, off by default, awaiting a look before it's
  turned on. The foundation course isn't weathered yet.
- **Phases 3–5 to come.**

### As built (phase 2)

`walls/weathering.rs` (`weather_walls`) differs from the plan below in these ways:

- **It's a repaint pass, not part of the infill.** Windows are placed after the
  rooms, long after infill, so the pass runs after `place_windows` and before
  `place_openings`. It repaints only cells the infill pass actually placed
  (recorded by the editor), minus anything recorded since: the frame, roof and
  engawa. It places with `place_block_forced`, because an ordinary placement
  skips a cell already holding an equally dense block.
- **Weathering is limited, not a band.**
  - Rising damp shows only along some stretches of a wall: a second
    low-frequency noise gates it, so about half of all columns stay dry. The
    damp line's height also varies (1 to 2.6 rows).
  - Blobs are sparse, and edge wear alone never reaches the worn level.
  - Thresholds are 0.38 and 0.68.
  - Measured across 120 property-test houses on `heavy`: about 81% clean,
    10% worn, 8.5% darkest. `light` (age 0.6) never reaches the darkest level.
- **Levels and ramps.** There are always three levels, spread over the ramp:
  a two-step ramp only takes its weathered step at the top level.
- **"Lone" cells** are peaks and pits (every neighbour higher, or every one
  lower). A middle level between a lower and a higher neighbour is a gradient
  step, not a speck. The skip pass (lowering only) and the despeckle pass
  alternate until both are stable.
- **Pattern counts** (`WeatheringStats`) per house are in `HouseOutput` and
  `houses.json`. `pipeline_invariants_property_test_weathering` asserts no
  skips, no lone cells, at least 65% clean and at most 15% darkest for every
  culture.
- **How to try it:** the `weathering: none | light | heavy` spec field, and
  `--houses --weathering <level>`. With it off, houses are block-for-block
  identical to before; this was checked against the base commit for all three
  cultures.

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

Ramps in the data (phase 1), measured with `--ramps` (OKLab lightness `L`;
`dE` is the distance from the previous step, flagged above 0.10):

| Base (palette role) | Ramp | L per step | Notes |
|---|---|---|---|
| `white_wool` (medieval `primary_wall`) | white_wool → calcite → polished_diorite | .942 → .906 → .810 | Cool, not warm: white terracotta (.787, warm) is about as far from calcite as diorite is, but changes hue. polished_diorite's tile seams show next to soft wool; plain diorite (.795) is the alternative. Andesite (.627) is too far for a fourth step. |
| `white_concrete` (Japanese plaster) | white_concrete → polished_diorite | .869 → .810 | Concrete is darker than calcite, so calcite can't be its first step. Concrete powder was dropped because it falls under gravity, which rules it out above windows. |
| `stone_bricks` | stone_bricks → cracked_stone_bricks → mossy_stone_bricks | .579 → .565 → .567 | Texture and tint steps, not value steps. |
| `cobblestone` / `stone` | stone → cobblestone → mossy_cobblestone | .591 → .596 → .553 | Palettinator's quarry wall. |
| `smooth_sandstone` (desert) | smooth_sandstone → cut_sandstone → sandstone | .873 → .850 → .842 | Dry, so no moss. Almost pure texture change (smooth → banded → rough). |
| `polished_blackstone_bricks` (Japanese stone, medieval roofs) | polished_blackstone_bricks → cracked_polished_blackstone_bricks → blackstone | .295 → .275 → .267 | The cracked step has no stairs or slab, so stair roofs skip it. |
| `deepslate_bricks` | deepslate_bricks → cracked_deepslate_bricks | .396 → .373 | |
| planks | none | | Vanilla has no plank between oak (.626) and spruce (.471): dE .155. Palettinator's oak → spruce → dark oak breaks the small-steps rule, so wood gets no ramp for now. |

Ramps may merge: `white_wool` and `white_concrete` both end at
polished_diorite. So `less_worn` reverse links are left out, and validation
allows a missing reverse but not one pointing elsewhere.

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
