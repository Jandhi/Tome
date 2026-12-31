# Ship Builder — Interactive Co-Design

## Context

`src/generator/ships/` is the procedural ship generator. It was built by
**interactive co-design** — the user supplied each geometry algorithm step by
step, verified in-game via screenshots before moving on. (An earlier fully
procedural rib+plank generator was scrapped for its realism gaps — pointy
bow/stern, boxy sections — and replaced wholesale by this module.)

The working method was a tight build→screenshot→correct loop: each hull/deck/rig
algorithm filled in one at a time, as the user dictated it. This doc is the
running design log; the sections below are the algorithms in the order they
landed.

## Decisions

- **Approach:** interactive co-design — user drives each algorithm; we iterate
  from screenshots.
- **Ship sizes:** there is a **minimum ship size — no rowboat**. (Keel test
  lengths span ~14–46; a len-100 giant exercises the scaling.)
- **Verify loop:** live `build_ship` test run against the Minecraft server, then
  screenshots back. Offline ASCII as a fast pre-check.
- **Geometry:** self-contained. Reuse only the placement harness, the offline
  editor, palettes, and the buildings_v2 furnishing engine.

## Module layout

`src/generator/ships/`, declared in `src/generator/mod.rs`. Submodules appear as
the algorithm that needs them lands, so the tree reflects what exists.

```
src/generator/ships/
  mod.rs          # ShipCtx / ShipSpec / ShipOutput + build_ship entry; Placement / ShipDir
  keel.rs hull.rs rudder.rs deck.rs   # Stage 1–2 geometry
  additions.rs additions/             # railing, bowsprit, masts/sails, helm, companionway, …
  levels.rs interior.rs               # Stage 3 interior levels + furnishing
  tuning.rs       # central tuning surface — every hand-tunable constant
  blueprint.rs    # render_ascii diagnostic
  test.rs         # offline build + live build_ship (the screenshot loop)
```

## What we reuse (do not re-implement)

- `Placement` / `ShipDir` (`src/generator/ships/mod.rs`) — local→world transform
  and ship-relative facings.
- `World::synthetic_water(build_area, floor_y, water_y)` + `World::get_offline_editor`
  (`src/editor/world.rs`) — offline ocean flatworld.
- Live placement pattern: `GDMCHTTPProvider::new` → `World::new` → `Editor::new` →
  build → `editor.flush_buffer().await`, reading `waterline_y` from
  `get_motion_blocking_height_at(center)`.
- `data/palettes/ships/*.json` via `data.palettes.get(&"ship_oak".into())`.
- The **buildings_v2 furnishing engine** (`furnish::furnish_interior`,
  `rooms::ConstraintMap`, `footprint::find_largest_rect`) — Stage 3 interiors.
- `Editor` block writes, `Block`, `BlockForm`, `geometry` (Point2D/3D, Cardinal),
  `noise::RNG` (`RNG::new(i64)`, `rng.derive()`).

## The iteration loop (working agreement)

Per algorithm:

1. User describes the algorithm (e.g. "keel = slab line at y=0 from x=0..L";
   "each station's half-width = f(x)").
2. Implement it in the smallest fitting `ships` module, keeping all math in the
   local frame (`x`=stern→bow, `z`=±beam, `y`=up from keel), transformed by
   `Placement` — never bake world coords or hardcode facings (use `ShipDir` +
   `placement.world_cardinal`).
3. Run the offline test as a compile + sanity pre-check, dumping ASCII when useful.
4. User runs the live test and pastes screenshots:
   `cargo test build_ship -- --nocapture` (build area set over water with
   `/setbuildarea`).
5. Correct from the screenshot; repeat until the stage looks right, then next
   algorithm.

## Conventions to hold

- Local frame only; transform via `Placement`. Bow = local +x.
- Stair/trapdoor/ladder/slab facings: always derive from a `ShipDir` via
  `placement.world_cardinal(dir)`. Never hardcode a `Cardinal`.
- `RNG::new` takes `i64`; use `rng.derive()` per placer.
- Watertightness is a property of the shell algorithm — keep a sealed inboard face.
- NBT reference ships in `data/structures/ship/` are **visual reference only** and
  use the plural `palettes` key (won't parse via `NBTStructure`). Not placed by code.

## Verification

- **Offline (fast, every change):** `cargo test ships:: -- --skip _live`
  runs the property + offline-editor builds and asserts; `cargo check` for
  compile-only. (Offline tests write `output/ships/*.txt`.)
- **Live (screenshot, per stage):** `cargo test build_ship_live -- --nocapture`
  against the GDMC server with a water build area.

---

## Algorithms (user-supplied, step by step)

> The algorithms in the order they landed. Rough notes sketch the math/intent;
> the implementation lives in the `ships` module noted per section.

### Stage 2 — Deck & above-water

1. **Initial deck** — **implemented** (`deck.rs`). Covers the hull's open top (the
   hollow at the waterline, `y = depth`) with **top slabs** — the floor that
   further superstructure is built on. Deck cells = the hull's top-layer interior
   cells (`HullModel.interior` filtered to `deck_y`). Own `Deck` palette component
   (defaults to the same wood). Not waterlogged (at/above the surface).

2. **Deck additions (size-gated)** — framework in `additions.rs` (`SizeTier`,
   `DeckAddition`, gating). Each addition is **its own submodule** under
   `additions/` (e.g. `additions/gallery.rs`) — they're complex. `ShipOutput.tier`
   carries the derived tier.

   **Size tiers** (from length, tunable): Small ≤20 · Medium 21–30 · Large 31–40 ·
   Huge 41+. `mast_count`: 1 / 2 / 3 / 3. `extra_decks`: 0 / 1 / 1 / 2.

   **Catalog + gating** (`SizeTier::has`):
   | Addition | Gate |
   |---|---|
   | MainRailing (required) | all |
   | Masts + sails (required) | all (count scales) |
   | Bowsprit (required) | Medium+ |
   | AdditionalDeck (gun deck, windows/gun ports) | Medium+ |
   | CargoHatch (+ stairs below) | Medium+ |
   | Helm | Medium+ |
   | Forecastle (bow box structure) | rolled, length 38+ |
   | Gallery (stern box structure) | rolled, length 32+ |
   | Cabin / deckhouse | rolled, length 38+ |

   **Small fittings — implemented** (`additions/fittings.rs`, one module each in
   `additions/fittings/`). Built last, after the gun ports are cut, on their own random
   stream: a ship with none is block for block the ship it was before. Each has a minimum
   ship length and a chance per tier (`tuning.rs`, `*_ODDS`); `ShipSpec::with_fittings` and
   `--ships --fittings` force them.
   | Fitting | From length | Notes |
   |---|---|---|
   | Trim | 26 | dark band along the gun ports, round the stern too |
   | Figurehead | 26 | dragon, eagle, scroll or mermaid; needs sides 3 rows high (mermaid 4) |
   | Windows | 26 | glass and shutters in every other gun port |
   | Stern lanterns | 26 | not under a gallery; only the corner ones under a spanker's boom |
   | Shrouds | 32 | two lines a side per mast, from the rail to under the platform |
   | Boarding ladders | 32 | waterline to a gap in the rail; lit from length 41 |
   | Anchors | 32 | one each bow, clear of the gun ports |
   | Capstan | 32 | not rolled together with the boat |
   | Awning | 32 | only cultures listed under `awnings` in `data/ships.yaml` |
   | Deck cargo | 32 | heaps along the rail |
   | Ship's boat | 38 | where there is room to walk round it |

   **Gallery tips (user):** a "box" of **upside-down stairs**, **5 long**, width =
   **hull beam − 2** (e.g. beam 11 → 9 wide). Window holes in a **secondary colour**;
   optional back wall + door to close it. Stairs/slabs decoration on top; windows,
   torches, final detail. (No single correct design — varies.)

   **Gallery, forecastle, deckhouse — implemented** (`additions/{gallery,forecastle,deckhouse}.rs`
   on `additions/structure.rs`). Each module plans its own blocks from the deck outline, or
   nothing where it does not fit, and records a `Structure` in `DeckState::structures`: the
   cells it covers, the cells to keep free for its door, and its tops. Railing, masts, sails,
   helm, hatches and crew read only that, so another structure needs no change to them. All
   three follow the ship's outline (plain boxes looked wrong): the gallery's walls carry on up
   from the hull's sides and lean out one block, in one tier or two (length 41+), or with a
   second storey where it has room; the deckhouse narrows with the deck's edge, under a curved
   roof with or without a raised middle. A long gallery or forecastle (rolled, length 38+)
   moves the nearest mast toward the middle, so no mast ever stands inside one. The rooms are
   still unfurnished.

   **Additional deck — implemented** (`additions/additional_deck.rs`). Walls rise
   from the main deck following the hull's waterline outline (`HullModel.top_half`),
   curving **inward (tumblehome)** as they climb (gentle, scales with height); **gun
   ports** every ~2 blocks on the sides, each **randomly a trapdoor lid or an open
   hole**; a new deck floor (top slabs) caps the level. Level **height is a fn input**
   (`level_height(tier)`, const 4 for now, later size-scaled). Bowsprit support
   deferred to the bowsprit step. Built for all ships for now (size gating deferred);
   stacking multiple levels (Huge) is a follow-up.

   Tumblehome curves **inward at the very top** (cubic), stays **near-vertical at
   the stern** (aft ramp), and the step is **stair-bevelled on both faces** (inside
   upside-down + outside bottom). Stern is a **mix**: a small transom (`stern_min`)
   blended into the natural stern taper. Because `stern_min` *falls* toward the bow
   while the hull taper *rises*, their `max` used to carve a V-shaped **pinch** in the
   stern outline (the deck/walls/railing then followed the notch → weird stepped
   terraces); the stern side (`x ≤ peak_x`) is now forced **non-decreasing** via a
   cumulative max, so the transom blends into the hull as a clean flat-ish wall and
   stacked levels align. Gun ports sit 2 above the deck floor. Levels
   **stack** (`num_levels`: Large+ may get 2) with **varied heights** (random 3–5),
   each level's inset top becoming the next level's base — rng-driven variation.

   _Above-water detailing TODO:_ rail/trim, windows, more refined topsides — per the
   "more detail above water" principle below.

   **Main railing — implemented** (`additions/railing.rs`). A short solid **bulwark**
   course (`BULWARK_HEIGHT`, 1 for now) capped with a **fence rail** around the
   **topmost open weather deck**. To sit on whatever the structural additions raised
   (not the raw main deck), the additions pipeline now threads a mutable
   `additions::DeckState { top_outline, top_y, railing }` — initialised to the main
   deck, updated by the additional deck(s) to their inset top outline + floor Y, and
   read by the railing. `ShipOutput.railing` carries the built `RailingModel`. So
   once size gating is on, a Small ship (no additional deck) gets the rail on its main
   deck; larger ships get it around the raised top deck — no manual coordination.

   _Verify on the live screenshot:_ rail follows the top-deck edge cleanly; bulwark
   height reads right (tune `BULWARK_HEIGHT`); no gaps/double-walls where it meets the
   additional-deck wall top.

   **Bowsprit tips (user):** length ≈ **a little less than half the hull length**
   (hull ~35 → bowsprit ~15). The mast that pokes out the front; sits on the
   bowsprit support; figurehead/decoration later.

   **Bowsprit — Approach B (`additions/bowsprit.rs`).** Reverse-engineered from the
   user's hand-fixed NBTs (`analyze_bowsprit_nbt`, ignored test): the prow is **the hull
   continued forward** — a flared cross-section (rounded bilge, `PROW_FLARE_POW`)
   tapering in plan to a **stem point** and in section to a **keel point**, decked +
   railed on top, **solid for Small ships / a hollow shell** (with a deck-floor slab)
   for larger. It rebuilds the forward `~0.30·length` of the bow (blending from
   `hull_top_half` at `x0`) and runs out `ext` past the bow to the stem, with the keel
   point sweeping up from the keel crest (`keel_top`) to the deck. The spar projects on
   from the stem (`reach_factor`-shortened by rake). Threaded `keel` into `DeckContext`
   for the crest. **Shell smoothing** added: the flaring bilge outer edge and the deck
   rim are beveled with inboard-facing upside-down stairs, and the deck surface is top
   slabs (matching the ship deck) — the `//---//` look from the NBT. Stair facings are
   stored per cell (`stair_at`), decoupled from the spar's flip. Checkpoint commit
   `c8bed1b` precedes this; if the hull seam looks bad, revert and move to Approach A
   (fold into `hull.rs`). Underside steps are smoothed with upside-down stairs (`prow_bevel`); the
   prow-top edges get `rail` fences. The centerline (z=0) spar projects on from the prow
   point (`REACH_FRACTION = 0.4·length`, **shortened by `rake.reach_factor()`** so steep
   rakes don't climb away). Rake is still `BowspritRake::pick` (all four with a deck). **Smoothed:** the spar (z=0) is tracked at **half-block
   resolution** (`ramp`) — per column a slab (flat), a single stair on a half-block step
   (upside-down in the cell's upper half, right-side-up in the lower), or, on a
   **full-block step**, a **double-stair wedge** (`push_step`): an upside-down stair on
   the lower cell + a right-side-up stair on the upper, facings flipped opposite so the
   two bevels meet into one continuous diagonal (stairs "on both sides"). Top/bottom
   slabs across columns give the shallow "two slabs" ramp. The knee is the same 45°
   wedge brace from the bow to the spar underside. `RAKE_STAIR_FACE` is the stair-facing
   flip candidate (upside-down stairs auto-face its opposite). This needs
   stair/slab variants, so the `Spar` palette role is **plank wood** (`PrimaryWood`),
   not a log. **Two roots converge** (per the user): primary at the **hull bow tip /
   stem**; with a raised deck, a secondary at the **deck bow**, the knee rising from
   the bow tip to meet the forward spar.
   **Rake** (`BowspritRake` enum: Straight/Gentle/Medium/Steep) is **chosen by
   `BowspritRake::pick(has_deck, rng)`**: a raised deck gives a high anchor so **all
   four** are allowed (Straight = horizontal at `top_y + DECK_CLEARANCE`, clearing the
   bow rail); without a deck, Straight is excluded and we pick among the **angled**
   rakes (rakes up from the low stem). Randomised for now — _later a higher-level
   system may decide which parts/rake go together per ship_ (so the selection lives in
   one `pick` fn, separate from the pure `build_bowsprit_model`). `BowspritModel`
   (spar + knee + tip) is recorded on `ShipOutput.bowsprit`. Built for all ships for
   now (Medium+ gating deferred, like the additional deck).

   _Verify on the live screenshot:_ spar clears the bow rail and reads as a beam; knee
   converges cleanly (tune the `k` offset / `DECK_CLEARANCE`); forward reach length
   looks right (tune `REACH_FRACTION`); log **axis** is along the spar (heading-derived
   x/z) not stacked; on a deckless/Small ship the Medium up-rake reads right.

   **Mast tips (user):** masts run down to the **very bottom of the ship**
   (keel-stepped) and stand **as tall as the hull length** (hull ~35 → main mast
   ~35 from the bottom). Secondary mast(s) a few blocks shorter. All masts **lean
   forward slightly** (helps sails/nests/rigging).

   **Spar tips (user):** add **spars** (the cross-pieces holding the sails),
   **angled slightly** for style. Add a spar at the **back** for the
   ~triangular rear (spanker) sail. Add the small **platforms** (crow's nests) on
   the masts.

   **Sail tips (user):** treat the wind as coming from a **slight angle** (not
   axis-aligned) for an organic look — rotate the **yards** to a consistent
   direction (max ~**45°** for square rig; keep a fleet's sails parallel). Sail
   shape depends on size / wind / yard angle; build each sail **separately** (not to
   one fixed plan) and tweak. **Courses** (bottom sails) **draw in at the bottom**
   (bottom corners secured to the hull); **topsails/topgallants/royals** are
   slightly **wider at the bottom** than the top (secured to the yard below). (The
   copy-paste-with-water building trick is workflow-only — N/A for generation.)

   **Square sails (deployed / `SailState::Full`) — implemented** (`additions/masts.rs`).
   A billowing **white-wool** sheet hangs from each main yard: **head** pinned just under
   its own yard ("bottom of the stays"), **foot** just above the next yard down — or, for
   the lowest sail, on `mast.sail_foot_base`: **2–3 blocks of open air above the deck
   *railing*** (`SAIL_FOOT_CLEARANCE`, +1 for a wide course). The clearance is measured above
   the rail, not the bare deck — the rail (`BULWARK_HEIGHT` + fence) is added at build time —
   so the course no longer lands on the bulwark. The sheet **bellies forward** (toward the
   bow, into a following wind): one wool block per `(z, y)` at `x = yard.x + bulge`, from the
   bulge field `billow_field`, which is **relaxed to a 1-block gradient** so neighbours never
   step >1 → a single **hole-free** surface (asserted by `square_sail_surface_has_no_holes`).
   Depth = **wind strength**, configurable via `ShipSpec::with_wind` (default `SAIL_WIND`);
   `SAIL_BILLOW_DIR` the direction (flip candidate). `ShipSpec::new` defaults to `Full`.

   Three **billow shapes** (`SailBillow`, `ShipSpec::with_sail_billow`; the live test
   cycles them so all show in one shot):
   - **`Domed`** (attempt 1) — curve runs **across the width**: a parabola in `z` (deepest at
     centre, pinned at the luff edges) × a `sin` down the height; the vertical **sides stay
     straight** at the yard. A pillow. `SAIL_BELLY_POW` tunes fullness.
   - **`Curtain`** (attempt 2, current default) — each row is **flat** (all blocks at one
     `x`), so the curve runs **down the whole length and the sides curve too**. A 1-D profile
     (`sin^SAIL_CURTAIN_CURVE_POW`, `p<1`) bulges **more drastically at the head/foot and
     flattens through the middle**, broadcast across the width; **larger sails curve deeper**
     (`SAIL_CURTAIN_SIZE_GAIN`). The no-holes relaxation caps the end-sweep at ~45°.
   - **`Combined`** (attempt 3) — a blend: the domed `sin`×parabola belly (centre-weighted),
     but the across-width factor only drops to `SAIL_COMBINED_EDGE` at the luff edges (not 0)
     **and those edges are left free** in the relax (curtain-style), so the **sides billow
     partway** instead of pinning flat. Fuller/rounder than `Domed`, more centre-weighted than
     `Curtain`. `SAIL_COMBINED_EDGE` = 0 → `Domed`, = 1 → `Curtain`.

   (Course-foot draw-in is a later pass.)

   **Spanker (deployed) — implemented** (`additions/masts.rs`, `spanker_billow`). The aft
   fore-and-aft sail (**wool**) is **bent to the gaff (head) and mast (luff)** with the
   **leech** the free aft edge — `build_spanker` records the flat (`z = 0`) `sail`
   quadrilateral. Under `Full` it bellies **sideways to leeward**, the side (`±z`) **rolled
   randomly per ship** for now (a real wind input would decide it later — that's the single
   spot to change): each cell offset to `z = depth · side`. `spanker_billow` pins the **head,
   luff and leech to 0** (so the canvas tapers onto the spars — the row under the gaff lands at
   `z = 0`, a **wool block bent onto the upside-down gaff stair**), but leaves the **foot (boom)
   free except at its two corners** (tack + clew, held by the luff/leech) so the foot **billows
   off the boom** for a less boxy belly. To exaggerate the wind, the **foot also arcs upward**
   in the centre (`SAIL_SPANKER_FOOT_LIFT`, 0 at the corners) — the bottom edge lifts off the
   boom (which stays visible below). The **leech** runs straight from the gaff tip to the boom
   tip, with at least one canvas row kept above the boom along its **full length**
   (`leech_top.max(boom_y+1)`) so the boom's aft end (clew) is **under sail, not a bare spar
   tip**. The interior starts at `dc.wind · SAIL_SPANKER_WIND_FACTOR`
   (spankers get large, so they billow deeper) and is **relaxed hole-free** (1-block gradient,
   foot underside excluded from pinning via the per-column `foot_cells`). Boom/gaff spar cells
   skipped. `Furled` keeps the stowed roll on the boom. Asserted by `spanker_sail_has_no_holes`.
   Rolled per ship by `MAST_SPANKER_CHANCE` (50%).

   **Jib (triangular headsail) — implemented** (`additions/masts.rs`: `triangle_xy`, `line_xy`,
   `jib_billow`). Set between three points: the **bowsprit start (A)**, **bowsprit tip (B)** and
   **foremast top (C)** (foremost mast = max `base_x`; A = the spar's inboard cell; B =
   `bowsprit.tip`). The filled triangle bellies **sideways to leeward** (same `spanker_side` as
   the spanker), relaxed hole-free (asserted by `jib_sail_has_no_holes`). **What's pinned at `z = 0`
   (over the bowsprit centreline) vs. free to billow:**
   - The **luff (B→C)** — the sail's **head/top edge**, which runs along the bowsprit-tip→first-mast
     **forestay**. It's pinned, so the sail's top lands at `z = 0` **on that stay line**, over the
     bowsprit, exactly as it would be tied to the forestay. The canvas (wool) *is* placed along it
     (it's no longer a bare rigging line — the sail covers the stay), so the head reads as sail, not
     a thin chain.
   - The **foot (A→B)** touches the bowsprit at **only `JIB_FOOT_HANGER_COUNT` (2) anchor columns**
     — the two ends (forward tack at the tip, clew inboard). Each anchor drapes a wool corner on the
     centreline and drops a **hanger tie** (chain/fence) to the spar top (`SAIL_JIB_FOOT_RAISE` = 3
     of clearance). The **rest of the foot is free**, so it billows **up off** the bowsprit instead
     of lying along its whole length (that earlier "row of feet" is gone).
   - The **leech (A→C)** and the interior are free → billow out to `z = d·spanker_side`.
   - **Curved outline (not a bare triangle):** the **foot (A→B)** and **leech (A→C)** edges bow
     gently **inward** (a hollow, `JIB_CURVE_FRAC` of edge length, capped `JIB_CURVE_MAX`) via
     `curved_sail_xy`, so the sail reads as cloth. The **luff (B→C)** — sail head → forward bowsprit
     tip, on the forestay — is the **only straight edge**. Built as the straight triangle **minus two
     `edge_bite`s** (each a simple, non-self-intersecting Bézier sliver) — an outline polygon would
     **self-intersect** where the two inward curves meet at the shared corner and even-odd fill would
     drop a whole sail section (the bug that left holes). `jib_sail_has_no_holes` asserts no interior
     holes on the curved outline.
   - **Head rigging bridge:** the sail's head corner stops **`JIB_HEAD_RIGGING` (4) blocks below the
     masthead** (`c_sail`, not the masthead `c_mast`); the gap from there up to the head is **pure
     forestay rigging** (no canvas), so the jib ties to the mast with rigging instead of
     ramming solid sail into the masthead. The bridge **starts one block higher than the masthead**
     (ties into the finial) and runs **two blocks tall per column using the cell *above* each step**
     (`[y, y+1]`). It **skips any cell already holding canvas wool** and explicitly includes `c_sail`,
     so a rigging block always lands **on top** of the sail's head wool block (not beside it / not
     carving it), while consecutive steps connect face-to-face down the diagonal.
   - **No sail-on-sail intersection:** before laying each canvas cell the jib checks the placement
     cache (`get_cached_block`) and **skips any cell already holding a sail** (`*wool`). Since the
     square sails + spanker (and any future sail) are placed earlier in `masts::build`, the jib never
     overlaps them.

   - **Stay always present + sail-state gating:** the **forestay stay is built whenever there's a
     bowsprit + foremast** (standing rigging), independent of the jib roll — so a ship with **no jib
     bent on** still shows its stay. The **canvas** is drawn only when the jib **rolled** (`has_jib`)
     **and** the sails are **set** (`draw_canvas = has_jib && Full`). With no canvas (no jib, or
     `None`/`Furled`) the **whole forestay stay** (bowsprit tip B → masthead, 2-tall, tied down to
     the bowsprit at its forward end) is rigging and nothing else; with canvas, only the head bridge
     is bare rigging and the rest of the stay is the canvas luff. Asserted by
     `jib_furled_is_rigging_only`.

   So the sail's head sits over the bowsprit on the stay, the foot pinches to 2 ties, and the body
   bellies to one side. The foremast pole/yards are skipped so the canvas never carves them.
   **Size-gated, chance rising with size** (`JIB_CHANCE_MEDIUM`/`LARGE`/`HUGE` = 55/80/100; Small
   has no bowsprit → none) and only when a bowsprit exists. Billow depth `dc.wind ·
   SAIL_JIB_WIND_FACTOR`. Placement verified by `jib_places_rigging_and_wool`.

   **Rigging material — `RiggingMaterial` (`additions.rs`, `additions/rigging.rs`).** All thin
   rigging lines (mast stays, jib forestay + foot hangers, shrouds) share **one per-ship
   material**: plain **fence** (60%), **fence-chain** (25%) or **bars-chain** (15%), rolled by
   `RiggingMaterial::pick` or forced with `ShipSpec::with_rigging` / `--ships --rigging`. A chain
   never links up sideways, so everything is built in fence and, last of all,
   `rigging::chain_straights` turns the straight runs (level or upright, two blocks or more)
   into chain and keeps fence, or puts iron bars, at the steps that hold them together. The
   block is `minecraft:iron_chain`; its old name `chain` no longer exists in current versions.
   Fence and bars are told to reach for a level chain by block state; whether that survives a
   neighbour update on a live server is untested.

   _Verify on the live screenshot:_ forestay reads as a clean diagonal from the bowsprit tip up to
   the foremast head (not occluded by the course); the jib foot floats above the bowsprit with
   short hanger ties (tune `SAIL_JIB_FOOT_RAISE`); fences read as the rigging line; no line carves
   the mast or yards.

   **Yard/sail stacking** is sized so the **lowest sail (course) is the largest** — yards
   are laid out **bottom→top** from the foot base (rail clearance excluded from the budget),
   each sail height weighted heaviest at the bottom and shrinking upward (`MAST_SAIL_GROWTH`);
   bottom yard is also widest. `MAST_YARD_SPAN_PER_SAIL` (now 11) sets how many yards/stays a
   mast gets — larger = fewer stays, taller sails. Asserted by `square_sails_largest_at_bottom`.

   _Verify on the live screenshot:_ curve reads as wind-filled (tune `SAIL_WIND`); billow
   faces forward (flip `SAIL_BILLOW_DIR` if not); sails span cleanly stay-to-stay with the
   lowest ending 2–3 above deck; no clipping into the mast or yards.

   **Masthead flags — implemented** (`additions/masts.rs`, `build_flag`). A small wool
   **pennant** streams **aft** off each mast's fence finial: **4–7 blocks long** (rolled
   per mast), **1 block tall** (`FLAG_HOIST_HEIGHT`; can taper from a taller hoist body).
   To read as cloth flapping (not a rigid flat plane), each column aft is **staggered in
   both `y` and `z`** on two out-of-phase sine ripples whose **amplitude grows toward the
   free fly end** (the hoist is pinned to the staff) — a curved 3-D ribbon, the wind on a
   slight angle. One heraldic **wool colour per ship** (`FLAG_COLORS`, hardcoded like the
   quartz sails until a cloth palette role exists); ripple phase + length seed rolled per
   ship and varied per mast. Flies regardless of `sail_state`. Tunables: `FLAG_*` in
   `tuning.rs`.

   _Verify on the live screenshot:_ flag reads as a flapping pennant (tune `FLAG_WAVE_AMP_Y`
   / `FLAG_WAVE_AMP_Z` / the freqs); streams clear aft of the rigging; length range looks
   right; colour variety across the fleet.

   **Helm (ship's wheel) — implemented** (`additions/helm.rs`, `DeckAddition::Helm`). A
   three-block fitting on the **quarterdeck** (centreline, **halfway between the aftmost mast and the
   stern**, but never closer than `HELM_STERN_CLEARANCE` (2) clear blocks to the stern railing; masts
   lean forward so a station below the aft mast's `base_x` is clear of the pole, and the wheel cell
   `hx-1` is kept on deck): a **lectern** base, a
   **fence** post, and an **open trapdoor as the wheel** — folded up **vertical on the stern (rear)
   side** of the post. A trapdoor hinges to the block **opposite** its `facing`, so `facing=stern`
   hinges it **onto the fence** (attached, not floating) with the disc standing on the rear as the
   wheel. Lectern/trapdoor are hardcoded oak for now (ship is `ship_oak`), the fence is palette wood.
   Built for all ships (Medium+ gating deferred). Asserted by `helm_places_wheel`.

   **Masts keel-stepped fix:** the mast pole now starts at **`y = 1`** (resting **on** the keel's
   bottom course), not `y = 0` (which poked through the keel underside).

   **Mast-to-mast stays — implemented** (`additions/masts.rs`). On **2+ mast ships**, a
   standing-rigging line (per `RiggingMaterial`) connects **each mast to the next** —
   **`MAST_STAY_THICK` (1) block thick** but run as a **4-connected staircase** (`step_line_xy`) so
   the diagonal connects face-to-face with no corner gaps. It attaches to the **top of the mast pole
   (below the fence finial)** and **skips the poles, finials, and flag cells**, so it never carves
   the masts or the masthead pennants. The finial itself is bumped from `MAST_TOP_FENCE` (2) to
   `MAST_TOP_FENCE_MULTI` (3) on multi-mast ships, so the taller top reads better with the stays.
   Asserted by `mast_stays_connect_tops`.

   **More detail above water (user principle):** above-water features need finer
   detail than the mostly-blocks/large-shapes underwater work — use stairs/slabs,
   trim, secondary colours, windows. Example idea: **side ladders as climbing ropes**
   for boarding.

   **Modularity:** each addition is a submodule `additions/<name>.rs` exposing
   `build(ctx, dc: &DeckContext)`; `additions::BUILD_ORDER` + `build_addition`
   dispatch run them. Adding one = new file + `pub mod` + match arm.

### Stage 1 — Underwater portion

The first stage builds the underwater portion of the boat, largely consisting of
the **keel**, **hull** (below-waterline shell), and **rudder**.

**Stage 1 rule:** any **stairs or slabs** placed as part of the keel, rudder, or
underwater hull must be **waterlogged** (`waterlogged=true` blockstate) **when built
on water** so they sit flush instead of trapping air pockets. **On land, nothing is
waterlogged** (threaded via `on_water` into `place_keel`/`cell_state`).

**Stage 1 design principle — palette-driven blocks:** as much as possible, the
block each step places should be looked up from a **palette role** (a named
ship-part → block mapping) rather than hardcoded, so the materials can be reassigned
/ edited later without touching the shape code. For now we wire it to `ship_oak`;
**the priority right now is getting the shape of each step correct**, with palette
roles as the seam that keeps materials swappable later.

**Stage 1 rule — land vs water footing:** the ship's vertical anchoring adapts to
the terrain at the anchor:
- **On water:** build the below-water portion below the surface as applicable — the
  keel's flat bottom sits `depth` below the water surface, structure rises to the
  waterline and above (current behaviour).
- **On land:** build **everything above the ground** — the keel's flat bottom rests
  on the ground surface, nothing buried.

**Resolved & implemented** (`mod.rs::build_ship`): the generator **auto-detects**
from the world at the anchor — `world.is_water(anchor)`. Water footing = keel
bottom at `motion_blocking_height - depth`, clamped to `ocean_floor_height` (rests
on the seabed in shallow water = "as applicable"). Land footing = keel bottom at
`get_height_at` (ground surface). `ShipOutput.on_water` reports which was used.

Sub-algorithms (to be detailed):

1. **Keel** — the backbone spine, and the parameter that **sets the ship's
   length**. (Reference: `1.png`.)

   Shape, from the reference image:
   - A **1-wide thin spine** along the centerline (local `z = 0`), running
     bow↔stern along x. _(Assumed thin spine per the image — confirm on first
     screenshot, not a deep solid beam.)_
   - **Longitudinal profile** (total length is **tip-to-tip**, stern post → bow tip):
     - **Stern (back, local origin, x=0):** a near-vertical **post**, rising from
       the flat bottom up to ~the waterline. The **rudder attaches here**.
     - **Flat bottom run:** the **majority** of the length, a single bottom course
       sitting at the lowest point (`depth` below water).
     - **Bow (front, +x):** the front **~15–20% of the length** is the **bow
       rake** — an upward **curve** from the flat bottom to ~the waterline at the
       bow tip, shaped with **full blocks + stairs + slabs**.
   - Block forms: the **flat run** is the single bottom course (top slabs, see
     below); the **bow rake** is a curve of blocks/stairs/slabs; the **stern post**
     is full blocks.

   Depth & materials:
   - **Keel depth (underwater height) is proportional to length.** A ~30-long keel
     sits ~5–6 blocks underwater; the smallest size only 1–2 blocks. (Roughly
     `depth ≈ length / ~5.5`, clamped to a 1–2 minimum.)
   - The keel is **mostly fully submerged**: the flat bottom sits `depth` below the
     waterline, and the bow/stern ends rise up to **about the waterline** — poking
     up to ~1 block **above** water only on the larger ships.
   - The **bottommost course of the keel is always a top slab** (slab in the top
     half of its cell), running the length — gives the keel a recessed, tapered
     underside.
   - **Largely full blocks**, with **stairs and slabs used for smoothing**
     transitions (the rakes and any curvature).

   Input & derivation:
   - **`length` is a passed-in parameter** (chosen per ship class upstream). The
     keel routine consumes it and derives a good keel of that length — depth, bow
     rake (~15–20% of length), stern post height (≈ depth), and the flat run
     (the remaining majority) are all scaled proportionally from `length`. I'll
     pick first-pass proportions and we tune them from the screenshot.

   Blocks: **`ship_oak` palette** (the default ship palette). Logs/planks for the
   flat run / post, matching stairs + slabs (waterlogged) for the bow rake curve
   and the bottom course.

   _All parameters resolved — ready to implement._

   **Status: implemented** (`src/generator/ships/keel.rs`, palette seam in
   `palette.rs`, build entry `mod.rs::build_ship`). Offline + property tests
   green. Final shape (per the user's sketch):
   - **Stern = straight vertical post + a couple of small base steps** (size-scaled,
     `stern_steps = (depth/2).clamp(1,3)`). Not a rake.
   - **Bow = a real parabolic stem curve** `y = depth · t²` (`BOW_CURVE_POW`),
     sampled per block-column and approximated: top slab (gentle) → upside-down
     stair (slope ≈ 1) → full block (steep, near the stem). Small classes degrade
     to a plain stair staircase (acceptable approximation).
   - Bottom edge is a continuous **top-slab** line (incl. the stern tip).
   - All step/curve stairs are **upside-down (top-half)** → solid keel top, curve on
     the underside. Waterlogged on water only; never on land.

   **Verify on the live screenshot:**
   - bow **stair facing/half** (the known MC flip point — `BOW_RAKE_STAIR_FACE` /
     `top_half` in `keel.rs`);
   - bow reads as an **actual curve** (tune `BOW_CURVE_POW` / the `0.18` length
     fraction);
   - stern reads **straight** with a clean couple-of-steps base;
   - **proportional depth** across sizes; **waterlogging** correct on water, absent
     on land.
2. **Hull (shell)** — built **upon the keel**, layer by layer. Each layer (a Y
   level) is a **stretched-teardrop-shaped outline** in the X–Z plane — only the
   **perimeter** is placed (interior left as air), so the hull is a hollow shell.
   The teardrop changes as layers rise (flare). Reference technique: the piratemc
   30-gun frigate tutorial (screenshots).

   **Blocks only for now** — slab/stair smoothing of the shell comes in a later
   pass. Palette: one `Hull` component role (per the per-component palette rule).

   From the piratemc tutorial:
   - Stretched teardrop, built in horizontal layers **from the keel up to the
     waterline**, **perimeter only** (interior air; deck/fill later).
   - Layer beam **expands** going up to a **max beam near the waterline**, then
     tumblehome above (above-water = a later stage).
   - Ref dims: length ~30, **max beam ~11** (≈ length/2.7); **stern rounded**, bow
     has tumblehome.
   - Tutorial says "pointy end at the back" — conflicts with our keel (fine bow,
     blunt stern); orientation resolved by the user below.

   **Implemented** (`hull.rs`):
   - Two plan shapes via `HullShape` (`ShipSpec::with_hull_shape`):
     **Teardrop** (asymmetric — fuller round bow, blunter/wider stern, widest ~⅓
     fwd; taper via `STERN_TAPER`/`BOW_TAPER`) and **Oval** (symmetric ellipse, both
     ends rounded, widest amidships).
   - Max beam ≈ `length / beam_ratio` — `beam_ratio` is an input param
     (`with_beam_ratio`, default `DEFAULT_BEAM_RATIO = 2.7`).
   - Vertical flare: beam 0 at the keel → max at the waterline via a rounded-bilge
     power curve (`HULL_BILGE_POW`).
   - Shell = **boundary of the 3D hull volume** (sides + underside exposed → placed;
     **top left open** = hollow). This seals the flare-ledge undersides (the earlier
     holes). Full blocks only; slab/stair smoothing later.
   - **Interior cleared to air on water:** the hollow interior cells (`HullModel.
     interior`) are set to air so the hull stays dry (skipped on land — already air).
     (Full dryness up to the rim awaits the above-water hull/bulwarks stage.)
   - **Respects the keel:** the hull volume stays strictly above the keel's **crest**
     (`KeelModel::top_profile()` — highest keel cell per station — fed to
     `build_hull_model`), so the keel protrudes below and its underside touches
     water. The hull floor conforms to the **bow rocker** *and* the solid **stern
     step-up** (sits on top of the steps rather than letting them poke through).
     Enforced by an offline invariant.
   - Live test alternates Teardrop/Oval across the fleet; offline writes both
     `hull.txt` and `hull_oval.txt` plan diagnostics.
3. **Rudder** — **implemented** (`rudder.rs`). A **solid raked fin** (filled X–Y,
   1 thick): vertical leading edge just aft of the post, **raked trailing edge**
   (bottom further aft, `RUDDER_RAKE`) smoothed with **stairs**, from the keel
   bottom up to the waterline. A **vertical line of fences** (1-block gap) connects
   the whole sternpost to the fin. Underwater cells waterlogged on water; the top
   not. Own `Rudder` palette component. Stair facing/half (`RUDDER_STAIR_FACE`/
   `RUDDER_STAIR_TOP`) are screenshot-flip candidates.

### Stage 3 — Interior: levels, connections, furnishing

Two goals: (1) **connect the deck levels and the hull interior** with stairs/ladders, and
(2) **furnish** the below-deck spaces — reusing the buildings_v2 furnishing engine. **Decisions
(user):** build **levels + connections first** (furnishing on top); divide the interior into
**cabins via bulkheads** (not one open volume); use **stairs where they fit, ladders as the
fallback**.

**Reuse (confirmed):**
- `buildings_v2::furnish::furnish_interior` (`pub(crate)`) — furnishes an arbitrary `Rect2D`
  against a seeded `ConstraintMap` from a `RoomFurnitureList`; returns the placed items. The whole
  engine is room-agnostic.
- `rooms::ConstraintMap` (`Empty`/`Blocked`/`BlockedReachable`/`UnblockedReachable`).
- `ctx.data.furniture` (`FurnitureData`: items + `rooms.yaml` lists + loot) — already on the ship's
  `LoadedData`.
- `footprint::maximal_rect::find_largest_rect` — largest interior rectangle from a boolean mask
  (carve furnishable rects out of the curved hull / each cabin).
- The furnish engine works in **absolute editor coords**; ships use **cardinal-only `Placement`**,
  so a ship-local rect maps to an axis-aligned world `Rect2D` cleanly.

**Shared prerequisite — `ShipLevels` model.** Enumerate the stacked enclosed spaces, each
`{ floor_y, ceiling_y, outline }`:
1. **Hold (orlop)** — inside the hull below the main deck; lay a flat plank floor ~2–3 above the
   keel (the hull bottom is curved/narrow), ceiling = main-deck slabs.
2. **Main deck** — `deck_y`.
3. **'Tween / gun deck(s)** — between the main deck and each raised additional deck (walls =
   tumblehome walls, ceiling = that deck's floor); already partly enclosed.
Built from `HullModel.interior`, `DeckModel`, `DeckState` (additional decks track inset outline +
`top_y`).

**Task B (first) — connections (`additions/companionway.rs`; wire `CargoHatch`).** Cut a hatch
(hole + coaming) through a deck/floor at a clear spot (centreline, clear of masts/helm); connect
adjacent levels with a **short straight stair flight** where headroom/footprint allow (geometry
mirrors `floors/stairs.rs`), else a **ladder column** (`ladder[facing]`). Links: main deck ↔ hold,
raised deck ↔ main deck, stacked decks ↔ each other (Huge). Reserve hatch cells `Blocked` for the
later furnish pass so furniture routes around them.

**Bulkheads.** Divide the tween/hold volumes into cabins with dividing walls + a door before
furnishing — e.g. a stern **great cabin**, **crew quarters**, **galley**; below, the **hold**.

**Task A — furnishing (`additions/interior.rs`).** Add ship room keys to `data/rooms.yaml`
(`hold`, `gun_deck`, `captain_cabin`, `crew_quarters`, `galley`) from mostly-existing items + a few
ship items (hammock, cannon, sea-chest). Per cabin: rasterize its outline → `find_largest_rect` →
world `Rect2D` → `ConstraintMap` (seed `Blocked` for masts/hatch coamings/posts) → `furnish_interior`
with that level's `floor_y`/`ceiling_y`. Guard ≥2 headroom.

**Pipeline order:** `…masts/helm` → levels model → connections → bulkheads/floors → furnish (added
after `Masts` in `BUILD_ORDER`; levels threaded via `DeckState`).

**Verification:** offline `furnish_ship_offline` (places furniture + loot, like
`build_furnished_houses_offline`); a connectivity invariant (every level's hatch stays reachable
after furnish); per-level ASCII dump. Live screenshot loop.

**Companionways — implemented** (`additions/companionway.rs`, wired as `CargoHatch`, built **last** so
the masts/helm exist to route around). Per interior level it lays the **hold floor** (planks; the gun
deck's floor is the existing main deck), cuts a **hatch** through the level's ceiling, and drops a
**stair flight** to the floor (a **ladder** with a backing post when there's no clear straight run).
The connector sits **off the centreline** (`z = cz != 0`) so it never fouls the keel-stepped masts
(at `z = 0`); the stair run is the most central window of `drop + 2` stations with deck.
- **Lead-in stair:** a **right-side-up** stair at the deck level, one station back toward the
  approach, so it steps down toward the hatch and you walk onto it smoothly instead of dropping in.
- **Weather-deck hatch:** the ceiling opening spans the top **three** steps (headroom to walk down),
  covered by **openable trapdoor lids** (oak, `half=top`, closed, flush with the top-slab deck) that
  **open to the side** (a beam direction) so they swing clear of the fore-aft stairway; below-decks
  hatches stay open holes.
- **Bottom step skipped:** the lowest step (at `floor_y`) isn't placed — you step straight onto the
  deck / laid floor it would land on.
- **Underside thickness:** each step gets an **upside-down stair beneath it** (same facing) so the
  gangway reads as a solid, sloped flight rather than thin floating steps.
- **Mirrored on large ships:** `Large`+ ships get a **mirrored pair** of flights (port + starboard,
  `±cz`) for a symmetric gangway; the whole flight is factored into `place_stair_flight`.
Hatch + connector cells are recorded on `DeckState::hatch_cells` → `ShipOutput.hatch_cells` for the
later furnish pass. Asserted by `companionways_connect_levels`. _Stair **facing/half** and the exact
landing are screenshot-flip candidates._

**Giant ship.** `giant_ship_length_100` (offline smoke) + `build_giant_ship_live` build a
keel-length-**100** ship — everything (hull depth/beam, mast height, levels) scales off the length
(len-100 → depth ~18, beam ~37, mainmast ~105, hold + gun deck). Live needs a big water build area:
`cargo test build_giant_ship_live -- --nocapture`.

**Furnishing — implemented** (`interior.rs`, reusing the buildings_v2 engine). `build_ship` calls
`interior::furnish` after the additions: for each level with a matching `data/rooms.yaml` list
(`hold` / `lower_hold` / `gun_deck`; `captain_cabin` / `crew_quarters` / `galley` await bulkheads), it
carves the **largest interior rectangle** from the deck outline (`footprint::find_largest_rect`,
re-exported), transforms it to a world `Rect2D` (cardinal heading → axis-aligned), seeds a
`ConstraintMap` blocking the **masts** + **companionway hatches**, and calls
`furnish_interior(...)`. Furniture stands one above the laid floor; ceiling items hang under the deck
above. **Perf:** the rect is capped to `FURNISH_MAX_SPAN` (14) per side and the cargo rooms use a
**single optional pass** (no `fill_threshold` → not the aggressive multi-pass packing) — without
these a len-100 ship's huge holds took ~130 s; now the whole offline suite is ~3 s.

**Bulkheads → cabins — implemented** (`interior.rs`). The **gun deck** is divided **fore→aft** into
**cabins** by plank **bulkheads** (full-height across the rect's beam, with a 2-tall centreline
**doorway**): a stern **great cabin** (`captain_cabin`), then **crew quarters**, then the **galley**
(`CABIN_ROOMS`, stern→bow; count from the rect length / `CABIN_MIN_LEN`, capped at 3). Each cabin is
furnished from its own `rooms.yaml` list via the same `furnish_local_rect` path (transform → seed
masts/hatches → `furnish_interior`). Holds stay single-rect cargo. Verified by
`ship_interior_furnished` (cargo in the holds + beds from the cabins). _Doorways are open gaps for
now (a real door block is a follow-up); cabin room assignment is fixed stern→bow._

**Stacked lower holds + mast ladders — implemented** (`levels.rs`, `companionway.rs`). A deep hull is
divided into **multiple stacked hold levels** (the **hold** under the main deck, then **lower holds**
below it for as long as the hull stays deep + wide enough — `build_ship_levels` walks down in
`HOLD_MAX_HEIGHT` steps to `HOLD_KEEL_CLEARANCE`). The companionway lays every hold floor; the **stair
companionway** serves the upper decks (gun deck + main hold), and the **lower holds are reached by
ladders on the masts** — the keel-stepped masts run down the centreline through every level, so a
ladder on a mast's **aft face** (`base_x - 1`, `z = 0`, facing the stern → its back is the mast)
spans them, with a 1-cell hole cut through each hold floor at the ladder. Built only when there's
more than one hold level. Verified by `giant_ship_length_100` (len-100 → 5 levels / 3 lower holds /
mast ladders).
