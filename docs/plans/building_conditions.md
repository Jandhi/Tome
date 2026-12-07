# Building conditions

Status (2026-11-29): built on `claude/building-conditions-249397`, stacked
on the weathering PR (#59). Code: `buildings_v2/condition/` (`decrepit.rs`,
`ruin.rs`, `overgrowth.rs`); rates in `data/conditions.yaml`.

A house is built in one of four conditions:

| Condition | Weathering | Damage | Lived in |
|---|---|---|---|
| `new` | light (× 0.6 of the level) | none | yes |
| `aged` | the level (heavy by default): today's houses | none | yes |
| `decrepit` | × 1.35 | small, cosmetic (below) | yes |
| `ruin` | × 1.5, wetter where open to the sky | collapse (below) | no: no NPCs, most furniture gone |
| `burnt` | none: charred and sooted instead | fire (below) | no: no NPCs, only stone and iron furniture left |

`condition` is a house spec field (`new | aged | decrepit | ruin`) and a
`--condition` flag for `--houses`. Open means `aged` for `--houses`, which
builds exactly what it did before without the flag. Towns roll each house's
condition from its district's vibe (docs/plans/district_vibes.md); a town
`--spec` house that pins one is built in it.

The condition scales the weathering level's age (`walls::Weathering`), so
`--weathering none` still turns weathering off for every condition, and the
damage still happens.

## Decrepit: small, local damage

Runs after furnishing, on the finished house. Nothing changes in the room,
floor or stair plans, so `check_building_invariants` still holds and the NPC
anchors stay. Every choice draws from the house's own `condition` stream.

- **Roof holes:** 1 to 6 holes of 1–4 roof columns (one more per 30 roof
  columns), weighted towards the
  eaves (low roof cells) and joints (cells lower than a neighbour on both
  axes: valleys and hips). The whole roof column goes, so the hole shows
  sky. Never over a stair, the air above a stair, a bed or an attic ladder,
  never in gable walls.
- **Worn shapes:** three in four roof columns next to a hole, and one in
  five along the eaves, wear down one shape (`decay_shape`): a full block becomes stairs
  (its back up the slope), stairs a slab on the same half, a slab goes.
- **Windows:** about half the glass panes gone (three windows in ten lose
  every pane, a third lose some); one glass window in three gets an open shutter, a trapdoor on
  the outside face beside it.
- **Walls:** 4–7 single wall-fill blocks knocked out or, in wood, rotted to a
  top slab. Never in a storey's floor or ceiling row, never within a cell of
  a door, never in the frame.
- **Overgrowth** (1.6× the shared rates): cobwebs in some rooms' upper corners and the attic's
  eaves; vines down the outside of the wettest wall cells (weathering's wet
  score); grass and ferns (dead bushes on sand) at the wall foot.

## Ruin: slicing from the top

One **severity** `s` per ruin (rolled `0.15..1`) drives every step, so the
house reads as one coherent state: low `s` is a roof caved in at patches,
middle `s` a roofless shell with ragged walls, high `s` walls down to the
ground floor in places, with breaches.

The pass works on every block the house placed (an editor log around
`build_house`), and runs after the cellar, so the house is first built whole
(its invariants checked), then collapsed.

1. **Cut surface.** Per column, `cut(x, z) = top − depth(x, z)`, where `top`
   is the house's highest block and `depth = s × height × (a + b × n(x, z)) +
   tilt`, `n` low-frequency 2D noise in `0..1`. Every house block above the
   cut goes. The tilt deepens the cut towards one side so the house reads as
   falling one way.
   **Erosion by material:** each block's own cut sits higher by `3 × (1 −
   erosion)` blocks, `erosion` its material group's rate (the group is the
   material's folder under `data/materials/`; `data/conditions.yaml`: wood
   1.0, plaster and wool 0.7, stone 0.25). So timber frames and plank walls
   go first and a stone ground storey stands longest. The roof is the
   exception: it falls with its rotting timbers whatever its tiles are made
   of, so its cells take no hardness and their cut drops a further `0.4 ×
   severity × height`.
2. **Silhouette.** Wall columns get a small bonus over interior ones, frame
   posts and corners a large one, so posts and gable peaks stand up. The
   cut map is smoothed (no lone 1-wide spike or pit, posts excepted), then
   finer 3D noise takes 1–2 block bites just under the cut. Half the roof
   blocks left on the cut's rim, and a fifth of the others, wear down one
   shape (block to stairs to slab to gone), so broken edges step down.
3. **Wall cuts**, per wall segment (lowering that wall's columns' cut):
   - V or U notches from the top, likeliest over windows and doors and
     mid-run between posts;
   - openings widened: lintels gone, jambs bitten;
   - heavy ruins (`s` > 0.65): a full breach of a stretch down to the ground
     floor, rubble falling to the tilt side, corner posts left standing;
   - the odd 1–2 block hole mid-wall. Bigger holes only come from the cut,
     notches and openings, so they always reach the top or an opening.
4. **Floors and furniture.** Upper floors lose their cells above the cut.
   Of the furniture below it, most goes; a few pieces stay, some missing a
   block. Lights, beds, chests and carpets always go; doors mostly; glass
   panes all.
5. **Rubble.** A share of the removed blocks falls onto the highest
   surviving surface below (inside the plot): the block's own slab or stair,
   cobblestone or gravel, piling at most two high.
6. **Support.** Flood fill from the ground through what's left; anything
   unconnected goes, as does anything that needs a block under it (carpets,
   torches, doors, pots) and lost it.
7. **Weathering** runs after, on what remains, plus the floors now open to
   the sky, which count as rained on (wet). Grass, ferns and moss carpet grow
   on the wet open floors, and the decrepit overgrowth runs at a higher rate.

Ruins skip the exterior props and have no NPC anchors. Their checks
(`check_ruin`): no floating blocks, nothing outside the plot.

A ruin's town plot is gardened `overgrown` (docs/plans/district_vibes.md):
fences and paths kept, beds, features and props replaced by grass, ferns and
bushes.

## Burnt: gutted by fire

`condition/burnt.rs`. Where a ruin crumbles evenly, a fire starts somewhere and
spreads, so one end of a house may be gutted while the other is only
smoke-stained. One severity per house (`0.45..=1`) sets how far it got.

1. **Heat.** The fire starts at a random indoor spot. Heat is severity × (1
   there, falling to 0.45 at the farthest corner, plus up to 0.3 up the house,
   since fire climbs), plus noise. Every later step reads it.
2. **Fire.** A block burns when its material group's `burn` rate
   (`data/conditions.yaml`: wood and flowers 1, plaster and wool 0.9, ground
   0.2, stone and fired clay 0) times its heat passes 0.45. The timber frame
   has its own lower rate (`burn_frame`), so a charred skeleton outlasts the
   walls between it, and the lowest rows of a wall burn least. The roof falls
   with its timbers whatever its tiles, and leftover scraps of it go too.
   Masonry never burns, but where it was hottest the tops of the walls come
   down, like a ruin's. The ground floor's slab and everything below stay.
3. **Contents.** Furniture near the fire burns except stone and iron pieces
   (furnaces, cauldrons, anvils, grindstones, stonecutters), and glass breaks;
   lights, beds, banners and wooden doors go everywhere.
4. **Rubble and support.** A share of the fallen masonry and tiles lands as
   charred pieces on the surface below, never perched on a standing wall;
   timber goes to ash. The ruin's support check then removes anything left
   hanging.
5. **Char and soot**, along a one-way `charred` material link (validated at
   load like the others), further along the hotter it was:
   - logs → scorched (stripped dark oak, mangrove) → charred (dark oak) →
     ashen (pale oak, acacia), as `_wood` blocks so no pale cut end shows;
   - planks → dark oak planks;
   - white wool and concrete → light grey → grey;
   - sandstone → dripstone → dark terracotta with charcoal;
   - stone bricks, bricks → deepslate bricks → polished blackstone bricks;
   - cobblestone, stone, tuff → cobbled deepslate → blackstone;
   - dark prismarine → deepslate tiles.

   On timber, charcoal (coal blocks) shows only where the frame burnt through.
   Soot on masonry and plaster is heavier over every opening, and lone cells
   are smoothed away so it forms patches.
6. **Debris** on the indoor floors now open to the sky: fallen beams,
   drifts of grey and light grey ash (carpet), and 1-2 campfires, one still
   smoking after a hot fire. There is no weathering, moss, grass, vines or
   cobwebs: the fire is recent.

The check is the ruin's (`check_ruin`): nothing floating, no rubble outside
the plot.

## Verification

- `--houses --condition <c>` per culture, the four conditions side by side.
- `pipeline_invariants_property_test_conditions`: decrepit houses pass the
  building invariants, their damage avoids stairs, beds and doors; ruins
  pass `check_ruin`, over many seeds and every culture. Burnt houses pass
  `check_ruin` too, have no NPCs or growth, and char something. No cobweb,
  decrepit or ruined, hangs without a block above it and one beside it.
- Determinism: generator code uses `crate::util::{HashMap, HashSet}`.
