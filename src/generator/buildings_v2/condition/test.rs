use super::*;

#[test]
fn conditions_read_as_words() {
    for c in Condition::ALL {
        let yaml = serde_yaml::to_string(&c).unwrap();
        assert_eq!(yaml.trim(), c.label());
        assert_eq!(serde_yaml::from_str::<Condition>(c.label()).unwrap(), c);
    }
    assert_eq!(Condition::default(), Condition::Aged);
    assert_eq!(Condition::Aged.weathering_scale(), 1.0);
}
