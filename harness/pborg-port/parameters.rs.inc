    #[test]
    fn export_oborg_port_parameters() {
        let yaml = include_str!("../../harness/pborg.yaml");
        let text = crate::config_file::yaml_settings(yaml).unwrap();
        let settings = parse(&text, &BTreeMap::new(), SPECS).unwrap();
        check_relations(&settings).unwrap();
        let values = resolve(&settings);

        let effective = |class, race| {
            let policy = pick_for(&values[Param::caution_breeder_policy as usize], Some(class), race).0;
            PARAMETERS.iter().map(|&param| {
                let i = param as usize;
                let value = breeder_policy_layer(param)
                    .and_then(|layer| applied_breeder_layer(policy, layer))
                    .unwrap_or_else(|| pick_for(&values[i], Some(class), race).0);
                (SPECS[i].name, value)
            }).collect::<BTreeMap<_, _>>()
        };

        // Human is the paired-play race. Resolve every other race through the
        // full class-first resolver and retain only differences from Human.
        assert_eq!(RACES[0], "human");
        let common = effective(0, Some(0));
        let classes: BTreeMap<_, _> = CLASSES.iter().enumerate().map(|(class, name)| {
            let baseline = effective(class, Some(0));
            let overrides: BTreeMap<_, _> = baseline.iter()
                .filter(|(key, value)| common.get(*key) != Some(*value))
                .map(|(&key, &value)| (key, value)).collect();
            let races: BTreeMap<_, _> = RACES.iter().enumerate().filter_map(|(race, name)| {
                let delta: BTreeMap<_, _> = effective(class, Some(race)).into_iter()
                    .filter(|(key, value)| baseline.get(*key) != Some(value)).collect();
                (!delta.is_empty()).then_some((*name, delta))
            }).collect();
            let human_receipt: BTreeMap<_, _> = PARAMETERS.iter().filter_map(|&param| {
                let spec = &SPECS[param as usize];
                let value = baseline[spec.name];
                (value != compiled_default(spec, Some(class))).then_some((spec.name, value))
            }).collect();
            (*name, serde_json::json!({
                "class_index": class, "overrides": overrides,
                "race_overrides": races, "human_receipt": human_receipt
            }))
        }).collect();

        let path = std::env::var_os("OBORG_EXPORT_PARAMETERS").unwrap();
        std::fs::write(path, serde_json::to_vec(&serde_json::json!({
            "human_warrior": common, "classes": classes,
        })).unwrap()).unwrap();
    }
