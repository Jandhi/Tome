# Garden styles

One file per culture (`medieval.yaml`, `desert.yaml`, `japanese.yaml`), read by
`GardenStyle::for_culture` (`src/generator/open_space/garden_style.rs`) and used
by `furnish_garden` for every town house's back garden. A file holds what a
culture's gardens are made of and how often each thing happens; the shapes
(beds, ponds, trees, walls) and where they go stay in code. Unknown keys are
refused, so a typo fails loudly.

| Key | What it is |
|---|---|
| `layouts` | `[{layout, weight}]`: the layouts gardens are rolled from, in order (one entry: no roll). Layouts: `vegetable`, `flowers`, `orchard`, `work_yard`, `courtyard`, `zen`, `pond`, `moss`. A strip too shallow for beds is always a `work_yard`. |
| `walled` | When a garden is walled and closed (no gate, no garden path) instead of fenced: `{always: true}`, or `{big_house_area, big, other}` = percent chance behind houses whose frontage x depth is at least `big_house_area`, and behind the rest. |
| `fence` | `{post, gate, corner_lantern_chance}`: an open garden's fence; the gate gets its `facing`; leave the lantern chance out for none. |
| `wall` | `{base, body, coping, pier, pier_cap, creeper}`: a walled garden's wall. `base`/`body` are `[block, weathered block]` (weathered in patches); piers stand a block taller at corners, ends and every fourth cell; `creeper` is two leaf blocks mixed into climbing patches with vines down the inside (leave out for a bare wall). |
| `path` | The path from the back door to the gate: one block, or two laid alternately (stepping stones). |
| `lawn` | Noise patches over the ground, tried in order; the theme's ground where none matches. Each: `{noise: blotch\|hash, scale, salt, above, blocks, mix_salt, mix_above}`: `blocks[0]` where the noise is above `above`; with two blocks, `blocks[1]` where a second hash (`mix_salt`) is at or under `mix_above`. |
| `yard_wear` | Patches for a work yard's ground near the house (the theme's ground where none matches); leave out to use `lawn`. |
| `wall_props` | Props set against the house wall (a work yard's first is a woodpile). |
| `yard_extras` | A work yard's scattered extras. |
| `tufts` | `[{below, block}]`: on leftover lawn, the first entry whose `below` a per-cell hash is under; `$flower` picks from `flowers`. |
| `crops`, `flowers`, `pots` | Vegetable garden crops, one to each two-row bed (`minecraft:pumpkin` or `minecraft:melon` grows as a row of stems with fruit beside), flower bed and orchard flowers, a courtyard's pots. |
| `tall_flowers` | Two-block flowers (`minecraft:lilac`, no `half`) for the back of a flower border, against the fence; absent: the back row takes `flowers`. |
| `flower_soil` | Blocks under a flower border, mixed per cell; absent: the beds stay grass. |
| `trees` | `{shade_trees, wood, soil, shade, fruit}`: whether layouts other than courtyard (and zen, half the time) plant a shade tree; its wood (`oak`, `spruce`, `birch`, `dark_oak`, `cherry`; leaves follow, oak leaves for a wood without its own); a block under its trunk; the species a shade tree and an orchard's fruit trees are picked from (default `[shade]` and `[fruit]`), any `Tree` that `generate_tree` builds by its snake_case name (`shade`, `fruit`, `palm`, `azalea_shade`, `small_oak`, `medium_birch`, `large_pine`, `small_hedge`, ...; jungle, baobab and cherry species have no hand-built shape and are refused). A moss garden always grows an `azalea_shade`. |

Check a change with `cargo run --profile fast -- --gardens --culture <c>` before a town run.
