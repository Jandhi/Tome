use super::*;

#[test]
fn vibes_load_and_roll() {
    let data = VibeData::load().expect("district_vibes.yaml");
    let noise = decay_noise(1);
    for name in data.vibes.keys() {
        let mut rng = RNG::new(5);
        let mut counts = [0u32; Condition::ALL.len()];
        for i in 0..2000 {
            let c = data.roll_condition(Some(name), &noise, Point2D::new(i * 7, i * 3), &mut rng);
            counts[Condition::ALL.iter().position(|&x| x == c).unwrap()] += 1;
        }
        // Every vibe lets the stray chances through: decrepit and burnt.
        let burnt = Condition::ALL.iter().position(|&x| x == Condition::Burnt).unwrap();
        assert!(counts[2] > 0 && counts[burnt] > 0, "{name}: {counts:?}");
    }
    // Fallen districts decay far more than prosperous ones.
    let decay = |name: &str| {
        let mut rng = RNG::new(9);
        (0..3000).filter(|&i| matches!(data.roll_condition(Some(name), &noise, Point2D::new(i, -i), &mut rng), Condition::Decrepit | Condition::Ruin)).count()
    };
    assert!(decay("fallen") > 4 * decay("prosperous"));
    // A manor pool is untouched; a poor district's lots take cottages.
    assert_eq!(data.size_pool(Some("poor"), &[SizeClass::Manor]), vec![(SizeClass::Manor, 1.0)]);
    assert!(data.size_pool(Some("poor"), &[SizeClass::House, SizeClass::Hall]).iter().any(|(s, _)| *s == SizeClass::Cottage));
    assert_eq!(data.size_pool(None, &[SizeClass::House, SizeClass::Hall]).len(), 2);
}
