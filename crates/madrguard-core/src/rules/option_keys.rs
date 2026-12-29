//! Checks that every setting that a rule declares in its metadata exists.
//!
//! The keys are looked up in a real [`Config`], as it is written in
//! `madrguard.toml`. Whether a declaration is missing cannot be tested this
//! way.

use serde_json::Value;

use super::REGISTRY;
use crate::config::{Config, FieldPolicy, FieldType, Pattern, RequiredWhen};

/// A configuration in which no setting is absent. The defaults contain all but
/// the optional ones. The structures are written out, so that a new field
/// cannot be forgotten here.
fn complete_config() -> Config {
    let mut config = Config::default();
    config.metadata.fields = vec![FieldPolicy {
        name: "team".to_owned(),
        required: false,
        required_when: Some(RequiredWhen {
            status: vec!["accepted".to_owned()],
            paths: vec!["docs/**".to_owned()],
        }),
        field_type: Some(FieldType::Text),
        values: Some(vec!["platform".to_owned()]),
        pattern: Some(Pattern::new("[a-z]+").expect("pattern")),
    }];
    config
}

/// Looks up the key of a setting, such as `organization.ignore`. The key of a
/// list of tables also leads to the settings of its entries, such as
/// `metadata.fields.name`.
fn resolve(config: &Value, key: &str) -> Result<(), String> {
    if !key.contains('.') {
        return Err("it does not consist of a section and a name".to_owned());
    }
    let mut value = config;
    let mut parent = "the configuration".to_owned();
    for name in key.split('.') {
        let table = value.as_array().and_then(|list| list.first());
        value = table
            .unwrap_or(value)
            .get(name)
            .ok_or_else(|| format!("{parent} has no `{name}`"))?;
        parent = format!("`{name}`");
    }
    Ok(())
}

/// Describes each of the declared keys, given with the ID of their rule, that
/// does not exist.
fn problems<'a>(declared: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let config = serde_json::to_value(complete_config()).expect("serializable");
    declared
        .into_iter()
        .filter_map(|(rule, key)| {
            let problem = resolve(&config, key).err()?;
            Some(format!("{rule}: unknown setting `{key}`: {problem}"))
        })
        .collect()
}

#[test]
fn declared_settings_exist() {
    let declared = REGISTRY.iter().flat_map(|rule| {
        let options = rule.meta.options.iter();
        options.map(|option| (rule.meta.id, option.key))
    });
    let problems = problems(declared);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn complete_configuration_is_accepted() {
    let config = complete_config();
    let text = toml::to_string(&config).expect("serializable");
    assert_eq!(Config::from_toml_str(&text), Ok(config));
}

#[test]
fn misspelled_settings_are_found() {
    for key in [
        "links.network",
        "metadata.fields",
        "metadata.fields.name",
        "metadata.fields.type",
        "metadata.fields.pattern",
        "metadata.fields.required_when.paths",
    ] {
        assert_eq!(problems([("MG000", key)]), [""; 0]);
    }
    for (key, expected) in [
        ("organisation.ignore", "configuration has no `organisation`"),
        ("organization.ignroe", "`organization` has no `ignroe`"),
        ("organization.ignore.x", "`ignore` has no `x`"),
        ("organization.", "`organization` has no ``"),
        ("metadata.field.name", "`metadata` has no `field`"),
        ("metadata.fields.patern", "`fields` has no `patern`"),
        // The name in Rust, not in the configuration.
        ("metadata.fields.field_type", "`fields` has no `field_type`"),
        (
            "metadata.fields.required_when.path",
            "`required_when` has no `path`",
        ),
        ("organization", "section and a name"),
        ("", "section and a name"),
    ] {
        let problems = problems([("MG101", "style.list_marker"), ("MG000", key)]);
        assert_eq!(problems.len(), 1, "{key}: {problems:?}");
        let start = format!("MG000: unknown setting `{key}`: ");
        assert!(problems[0].starts_with(&start), "{problems:?}");
        assert!(problems[0].contains(expected), "{problems:?}");
    }
}
