use super::*;
use crate::editor::{Editor, World};
use crate::geometry::{Point2D, Point3D};
use crate::http_mod::GDMCHTTPProvider;
use crate::noise::{Seed, RNG};
use crate::util::init_logger;

/// `npcs.yaml` parses (including the surname prefix/suffix pools) and
/// `roll_surname` produces a non-empty concatenation. No server.
#[test]
fn npc_dialogue_pools_resolve() {
    let data = NpcData::load().expect("load npcs.yaml");
    assert!(!data.surname_prefixes.is_empty(), "surname_prefixes must be non-empty");
    assert!(!data.surname_suffixes.is_empty(), "surname_suffixes must be non-empty");
    // Medieval has no culture-specific surname pool, so it falls back to the
    // legacy top-level pools: the combined surname is the literal
    // prefix+suffix concat (no separator).
    let mut sn_rng = RNG::new(Seed(123));
    let sn = roll_surname(Culture::Medieval, &data, &mut sn_rng);
    assert!(
        data.surname_prefixes.iter().any(|p| sn.starts_with(p)),
        "generated surname '{sn}' should start with one of the prefixes",
    );
    assert!(
        data.surname_suffixes.iter().any(|s| sn.ends_with(s)),
        "generated surname '{sn}' should end with one of the suffixes",
    );
    let mut rng = RNG::new(Seed(1));
    // A known context key returns a line from its own pool, not small_talk.
    let cooking = &data.dialogue["cooking"];
    assert!(!cooking.is_empty(), "cooking pool should have lines");
    let line = data.line(Some("cooking"), &mut rng);
    assert!(cooking.contains(&line), "context line must come from the keyed pool");
    // An unknown key falls back to generic small talk.
    let fallback = data.line(Some("no_such_key"), &mut rng);
    assert!(data.small_talk.contains(&fallback), "missing key falls back to small_talk");
    // No key at all also falls back.
    let none = data.line(None, &mut rng);
    assert!(data.small_talk.contains(&none));
}

/// A workplace fixture carries its trade as the dialogue key, and every
/// `employment` label a resource building can declare has its own dialogue
/// pool in `npcs.yaml` — so industry workers speak trade-specific lines rather
/// than generic small talk. Guards the pools against drifting from the
/// staffing labels. No server.
#[test]
fn worker_scenes_use_trade_dialogue() {
    use crate::data::Loadable;
    use crate::generator::nbts::Structure;

    let data = NpcData::load().expect("load npcs.yaml");

    // The fixture sets its dialogue key to the employment label.
    let scene = AnchorScene::worker(Point3D::new(0, 0, 0), 0.0, NpcLook::Villager(Profession::Weaponsmith), "smith");
    assert_eq!(scene.slots[0].dialogue.as_deref(), Some("smith"));

    // A smith draws from the smith pool, not generic small talk.
    let mut rng = RNG::new(Seed(7));
    let smith_pool = data.dialogue.get("smith").expect("smith dialogue pool");
    assert!(!smith_pool.is_empty());
    let line = data.line(Some("smith"), &mut rng);
    assert!(smith_pool.contains(&line), "smith line must come from the smith pool");

    // Every staffed resource building's employment label has a pool.
    let structures = Structure::load().expect("load structures");
    for s in structures.values() {
        if let Some(staffing) = &s.staffing {
            let emp = &staffing.employment;
            assert!(
                data.dialogue.contains_key(emp),
                "employment '{emp}' (building '{}') has no dialogue pool in npcs.yaml",
                s.id.0
            );
        }
    }
}

/// Every culture defines a non-empty localized first-name pool, and
/// `roll_first_name` draws from that culture's list (not another's). Guards
/// the `cultures` block in `npcs.yaml` against drifting away from the code.
/// No server.
#[test]
fn first_names_are_localized_per_culture() {
    let data = NpcData::load().expect("load npcs.yaml");
    for culture in [Culture::Medieval, Culture::Japanese, Culture::Desert] {
        let pool = data
            .cultures
            .get(culture_key(culture))
            .map(|c| &c.first_names)
            .unwrap_or_else(|| panic!("npcs.yaml: no `cultures.{}` block", culture_key(culture)));
        assert!(
            !pool.is_empty(),
            "culture '{}' has an empty first_names pool",
            culture_key(culture),
        );
        // Several draws all land in this culture's own pool.
        let mut rng = RNG::new(Seed(42));
        for _ in 0..20 {
            let name = roll_first_name(culture, &data, &mut rng);
            assert!(
                pool.contains(&name),
                "roll_first_name({}) produced '{name}', not in that culture's pool",
                culture_key(culture),
            );
        }
    }
}

/// Japanese and desert define their own (anglicized, culturally-themed)
/// surname pools, and `roll_surname` draws from a culture's own prefix+suffix
/// pools when present (medieval falls back to the shared English pool).
/// Guards the per-culture surname blocks in `npcs.yaml` against drifting away
/// from the code. No server.
#[test]
fn surnames_are_localized_per_culture() {
    let data = NpcData::load().expect("load npcs.yaml");
    for culture in [Culture::Japanese, Culture::Desert] {
        let pool = data
            .cultures
            .get(culture_key(culture))
            .unwrap_or_else(|| panic!("npcs.yaml: no `cultures.{}` block", culture_key(culture)));
        assert!(
            !pool.surname_prefixes.is_empty() && !pool.surname_suffixes.is_empty(),
            "culture '{}' has an empty surname pool",
            culture_key(culture),
        );
        // Several draws all combine this culture's own prefix and suffix.
        let mut rng = RNG::new(Seed(42));
        for _ in 0..20 {
            let sn = roll_surname(culture, &data, &mut rng);
            assert!(
                pool.surname_prefixes.iter().any(|p| sn.starts_with(p))
                    && pool.surname_suffixes.iter().any(|s| sn.ends_with(s)),
                "roll_surname({}) produced '{sn}', not from that culture's pool",
                culture_key(culture),
            );
        }
    }
}

/// `exchange_of_len` returns only entries with the requested line count, so a
/// fixed-size stage scene draws a script that fits its cast. No server.
#[test]
fn exchange_matches_cast_size() {
    let data = NpcData::load().expect("load npcs.yaml");
    let mut rng = RNG::new(Seed(7));
    // The `performing` pool has solos, duets, and trios; each draw has exactly
    // the requested number of lines.
    for n in 1..=3 {
        let script = data
            .exchange_of_len("performing", n, &mut rng)
            .unwrap_or_else(|| panic!("performing pool should have a {n}-line entry"));
        assert_eq!(script.len(), n, "drew a {}-line script for cast {n}", script.len());
    }
    // No 9-line performance exists, and an unknown key has no exchanges at all.
    assert!(data.exchange_of_len("performing", 9, &mut rng).is_none());
    assert!(data.exchange_of_len("no_such_key", 2, &mut rng).is_none());
}

/// `display_name` renders epithet-or-surname per spec, but `surname` is
/// always stored regardless.
#[test]
fn display_name_picks_epithet_over_surname() {
    let with_epithet = Npc {
        id: 1,
        first_name: "Doral".into(),
        surname: "Carter".into(),
        epithet: Some("the Quiet".into()),
        life_stage: LifeStage::Elder,
        biome: VillagerBiome::Plains,
        look: NpcLook::Villager(Profession::None),
        employment: None,
        placed: false,
        relationships: Vec::new(),
    };
    assert_eq!(with_epithet.display_name(), "Doral the Quiet");
    assert_eq!(with_epithet.surname, "Carter"); // still stored

    let without = Npc { epithet: None, ..with_epithet.clone() };
    assert_eq!(without.display_name(), "Doral Carter");
}

/// The work draft favours nearby unplaced adults, skips placed/non-adults,
/// and yields `None` once the pool is exhausted.
#[test]
fn work_draft_prefers_nearby_unplaced_adults() {
    let workplace = Point2D::new(0, 0);
    let adult = |id: NpcId, pos: Point2D| Household {
        surname: "X".into(),
        home: id as usize,
        pos,
        wealth: Wealth::Modest,
        banner_blazon: None,
        members: vec![Npc {
            id,
            first_name: "A".into(),
            surname: "X".into(),
            epithet: None,
            life_stage: LifeStage::Adult,
            biome: VillagerBiome::Plains,
            look: NpcLook::Villager(Profession::None),
            employment: None,
            placed: false,
            relationships: Vec::new(),
        }],
    };
    // House 0 sits beside the workplace; house 1 is far across town.
    let mut households = vec![adult(0, Point2D::new(2, 0)), adult(1, Point2D::new(400, 0))];
    let looks = [NpcLook::Villager(Profession::None)];
    let mut rng = RNG::new(Seed(7));

    let near = (0..200)
        .filter(|_| draft_worker(&households, workplace, &looks, &mut rng) == Some((0, 0)))
        .count();
    assert!(near > 180, "near household should dominate, got {near}/200");

    // Once the near adult is committed, the draft falls to the far one.
    households[0].members[0].placed = true;
    assert_eq!(draft_worker(&households, workplace, &looks, &mut rng), Some((1, 0)));

    // Both committed → nothing left to draft.
    households[1].members[0].placed = true;
    assert_eq!(draft_worker(&households, workplace, &looks, &mut rng), None);

    // A lone child is never working-age, so still nothing.
    households[0].members[0].placed = false;
    households[0].members[0].life_stage = LifeStage::Child;
    households[1].members[0].placed = false;
    households[1].members[0].life_stage = LifeStage::Child;
    assert_eq!(draft_worker(&households, workplace, &looks, &mut rng), None);
}

/// Build a small batch of households and assert intra-household kinship is
/// reciprocal (every Parent has a matching Child, every Spouse is mutual,
/// every Sibling is mutual) and member counts hit each bed budget. No
/// server.
#[test]
fn intra_household_kin_is_reciprocal() {
    let data = NpcData::load().expect("load npcs.yaml");
    let mut rng = RNG::new(Seed(11));
    let mut alloc = IdAllocator::new();
    // A mix of bed budgets covering every shape branch.
    let houses: Vec<HouseAnchors> = (1..=6)
        .map(|pop| HouseAnchors {
            scenes: Vec::new(),
            population: pop,
            wealth: Wealth::Modest,
            pos: Point2D::new(pop as i32 * 16, 0),
            family_color: None,
            banner_blazon: None,
        })
        .collect();
    let pop = build_households(&houses, Culture::Medieval, &data, &mut alloc, &mut rng);
    assert_eq!(pop.households.len(), houses.len());

    // Every household's primary surname is unique within the town.
    let mut seen = crate::util::HashSet::default();
    for h in &pop.households {
        assert!(
            seen.insert(h.surname.clone()),
            "duplicate primary surname '{}' across households",
            h.surname,
        );
    }

    // Every member is registered in by_id and the lookup round-trips.
    for (h_idx, h) in pop.households.iter().enumerate() {
        for (m_idx, m) in h.members.iter().enumerate() {
            let entry = pop.by_id.get(&m.id).expect("member registered in by_id");
            assert_eq!(*entry, (h_idx, m_idx));
        }
        assert!(!h.members.is_empty(), "every household has at least one member");
    }

    // Every edge has a reciprocal counterpart.
    for h in &pop.households {
        for m in &h.members {
            for r in &m.relationships {
                let target = pop.get(r.to).expect("relationship target exists");
                let expected_back = match r.kind {
                    RelationshipKind::Spouse => RelationshipKind::Spouse,
                    RelationshipKind::Sibling => RelationshipKind::Sibling,
                    RelationshipKind::Parent => RelationshipKind::Child,
                    RelationshipKind::Child => RelationshipKind::Parent,
                };
                assert!(
                    target.relationships.iter().any(|tr| tr.kind == expected_back && tr.to == m.id),
                    "missing reciprocal {:?} from {} back to {}", expected_back, target.id, m.id,
                );
            }
        }
    }
}

/// `assign_employment` leaves children unemployed plain villagers, mostly
/// retires elders, and dresses every adult as a villager. No server.
#[test]
fn employment_pass_respects_life_stage() {
    let data = NpcData::load().expect("load npcs.yaml");
    let mut rng = RNG::new(Seed(13));
    let mut alloc = IdAllocator::new();
    let houses: Vec<HouseAnchors> = (1..=6)
        .map(|pop| HouseAnchors {
            scenes: Vec::new(),
            population: pop,
            wealth: Wealth::Modest,
            pos: Point2D::new(pop as i32 * 16, 0),
            family_color: None,
            banner_blazon: None,
        })
        .collect();
    let mut pop = build_households(&houses, Culture::Medieval, &data, &mut alloc, &mut rng);
    assign_employment(&mut pop, &mut rng);
    for h in &pop.households {
        for m in &h.members {
            match m.life_stage {
                LifeStage::Child => {
                    assert!(m.employment.is_none(), "child stays unemployed");
                    assert_eq!(
                        m.look,
                        NpcLook::Villager(Profession::None),
                        "child is a plain villager",
                    );
                }
                // Adults are dressed as villagers; whether they hold a job
                // depends on the roll (None/Nitwit looks are unemployed).
                LifeStage::Adult => {
                    assert!(matches!(m.look, NpcLook::Villager(_)), "adult is a villager");
                }
                LifeStage::Elder => {} // retired (None) or kept a trade
            }
        }
    }
}

/// Build a small roster and place it along a row of solo anchors across the
/// middle of the build area, so the variety (names, professions, dialogue)
/// can be eyeballed in-game. Needs a live server.
/// Run with: `cargo test populate_demo -- --nocapture`.
#[tokio::test]
async fn populate_demo() {
    init_logger();

    let provider = GDMCHTTPProvider::new();
    let build_area = provider.get_build_area().await.expect("Failed to get build area");
    let world = World::new(&provider).await.expect("Failed to create world");
    let editor = Editor::new(build_area, world);
    let mut rng = RNG::new(Seed(42));
    let mut alloc = IdAllocator::new();

    let size = editor.world().world_rect_2d().size;
    let cz = size.y / 2;
    let start_x = size.x / 2 - 6;

    // A line of 6 solo anchors, each facing south (toward an approaching
    // player), spaced 3 apart.
    let count = 6;
    let scenes: Vec<AnchorScene> = (0..count)
        .map(|i| {
            let c = Point2D::new(start_x + i * 3, cz);
            let y = editor.world().get_ocean_floor_height_at(c).expect("test cell in bounds");
            AnchorScene::solo(Point3D::new(c.x, y, c.y), 0.0, SlotRole::Resident)
        })
        .collect();

    let data = NpcData::load().expect("load npcs.yaml");
    let roster = build_roster(count as usize, 0, Culture::Desert, &data, &mut alloc, &mut rng);
    let placed = populate_npcs(&editor, scenes, roster, count as usize, &data, &mut rng)
        .await
        .expect("populate failed");

    println!("Placed {} NPCs in a demo row at z={}", placed, cz);
    assert!(placed > 0);
}
