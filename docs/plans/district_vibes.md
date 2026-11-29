# District vibes

Status (2026-11-29): built on `claude/district-vibes`, stacked on the building
conditions PR (#60). Code: `districts/vibe.rs`; odds in
`data/district_vibes.yaml`.

A district's **vibe** says what kind of place it is. It has two sides, kept
apart on purpose:

- **sizes:** how wealthy the district was when it was built. These are
  weights over the house sizes on ordinary lots: cottage, house, hall.
  Manors keep their own lots.
- **conditions:** how the district is kept now. These are weights over new,
  aged, decrepit and ruin (`buildings_v2::condition`).

When the two disagree you get a **fallen** district: big houses gone to
ruin.

| Vibe | Sizes (cottage/house/hall) | Conditions (new/aged/decrepit/ruin) | Weight (core/middle/outer) |
|---|---|---|---|
| prosperous | 0 / 30 / 70 | 35 / 60 / 5 / 0 | 4 / 2 / 0.5 |
| working | 0 / 75 / 25 | 15 / 70 / 13 / 2 | 2 / 4 / 3 |
| poor | 50 / 45 / 5 | 5 / 55 / 35 / 5 | 0.5 / 2 / 3 |
| fallen | 0 / 30 / 70 | 0 / 25 / 50 / 25 | 1 / 1 / 1.5 |

## How it is rolled

- **Each urban district** rolls its vibe on its own stream
  (`district_vibe_<id>`). The weights are those of the ring most of its lots
  lie in, so the core is likelier prosperous and the edges likelier poor or
  fallen.
- **Each house** on a lot draws its size from its district's size weights, on
  the house's `size` stream. A poor district's lots also take cottages.
- **Its condition** comes next, on the house's `condition.roll` stream:
  - first a **stray** chance for every house in town (3% decrepit, 0.5%
    ruin): the odd neglected house anywhere;
  - else the district's condition weights, with the decrepit and ruin odds
    swayed by up to ±60% by low-frequency noise over the town (`cluster`, a
    48-block wavelength), so neglect gathers along some streets.
- **Pins and exceptions:**
  - A `--spec` house that pins `condition` keeps it.
  - A manor is never a ruin (its family still holds it): a roll of ruin
    makes it decrepit.
  - A lot with no urban district keeps the even House/Hall pool and gets the
    stray chance only.

`--vibes a,b,...` on a settlement run (live or offline) pins the districts'
vibes in district order, cycled, instead of rolling them; an unknown name is
refused before anything is generated.

## Town fires

In `fire.chance` percent of towns (25; `--fire` forces one) a fire starts at
the middle of a random urban lot, on the town's own `town_fire` stream. Every
house within `fire.radius` blocks (40) burns with odds of `fire.peak` percent
(95) where it started, easing off with the square of the distance to nothing
at the radius, on the house's own `fire` stream. So the heart of it burns
almost whole and the edge is ragged. A fire overrides the vibe's roll, but
not a pinned spec, and a manor is never burnt (decrepit instead).
`metrics.json` records `fire_origin`.

## What follows from the condition

- **Ruins:** no household (no NPCs). Their garden is the `overgrown` layout:
  - fence, gate and path kept;
  - no props, lantern or set piece;
  - the beds tall grass, ferns and bushes (dead bushes on sand), and a
    self-sown tree half the time.
- **Burnt houses:** no household either. Their garden is the `scorched`
  layout: fence, gate and path kept; no props, lantern, set piece, tree or
  tufts; the ground burnt to coarse dirt and gravel, a dead bush here and
  there.
- **Decrepit houses:** the household is one wealth tier poorer than the
  house's size says (`Wealth::poorer`).
- **Reports:** `metrics.json` records `district_vibes` and
  `buildings_by_condition`.

## Later

- The chronicle and district names could mention the vibe, for example an
  "Old Quarter" for a fallen district.
- Palette styles could follow built wealth.
