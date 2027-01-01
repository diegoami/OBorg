    #[test]
    fn export_oborg_port_settings() {
        let yaml = include_str!("../../harness/pborg.yaml");
        let data = crate::config_file::yaml_settings(yaml).unwrap();
        let mut env = FakeTxt::new(data.as_bytes());
        let (formulas, old) = read_txt_settings(&mut env);
        assert!(!finish_txt_settings(&mut env, formulas, old), "{:?}", env.out);
        record_class_commons(&mut env.st.core);

        let classes: std::collections::BTreeMap<_, _> =
            crate::config_file::CLASSES.iter().enumerate().map(|(id, name)| {
                apply_class_settings(&mut env.st.core, id as i32);
                let settings: std::collections::BTreeMap<_, _> = target_settings()
                    .map(|(i, setting)| (setting.name.to_str().unwrap(), env.st.core.cfg[i]))
                    .collect();
                (*name, settings)
            }).collect();
        let path = std::env::var_os("OBORG_EXPORT_SETTINGS").unwrap();
        std::fs::write(path, serde_json::to_vec(&classes).unwrap()).unwrap();
    }
