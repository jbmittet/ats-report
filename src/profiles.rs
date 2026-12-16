use serde::Deserialize;
use std::sync::LazyLock;

const DEFAULT_PROFILES_TOML: &str = include_str!("../data/profiles.toml");

#[derive(Debug, Clone, Deserialize)]
struct ProfilesFile {
    profiles: Vec<Profile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub(crate) name: String,
    pub(crate) display_name: String,
    #[serde(default)]
    pub(crate) tracked_skills: Vec<String>,
    #[serde(default)]
    pub(crate) requirements: Vec<ProfileRequirement>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ProfileRequirement {
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) any_skill: Vec<String>,
}

static BUILTIN_PROFILES: LazyLock<Vec<Profile>> = LazyLock::new(|| {
    toml::from_str::<ProfilesFile>(DEFAULT_PROFILES_TOML)
        .expect("built-in data/profiles.toml must be valid TOML")
        .profiles
});

/// The profile name that selects general, role-agnostic advice (no profile),
/// unless `profiles.toml` defines a profile with that name.
pub(crate) const GENERAL_PROFILE: &str = "general";

impl Profile {
    /// A built-in profile from `data/profiles.toml`, by case-insensitive name.
    pub fn named(name: &str) -> Option<Self> {
        find_profile(&BUILTIN_PROFILES, name)
    }

    pub(crate) fn matches_skill(&self, skill_name: &str) -> bool {
        self.tracked_skills.iter().any(|s| s == skill_name)
    }
}

/// Resolve a `--profile` name: `Ok(None)` means general advice, `Err` carries
/// the comma-separated list of available names.
pub(crate) fn resolve_profile(name: &str) -> Result<Option<Profile>, String> {
    resolve_in(&BUILTIN_PROFILES, name)
}

fn find_profile(profiles: &[Profile], name: &str) -> Option<Profile> {
    profiles
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
        .cloned()
}

/// Every name `--profile` accepts, `general` included exactly once.
fn profile_names(profiles: &[Profile]) -> Vec<&str> {
    let mut names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
    if !names
        .iter()
        .any(|n| n.eq_ignore_ascii_case(GENERAL_PROFILE))
    {
        names.insert(0, GENERAL_PROFILE);
    }
    names
}

fn resolve_in(profiles: &[Profile], name: &str) -> Result<Option<Profile>, String> {
    if let Some(profile) = find_profile(profiles, name) {
        return Ok(Some(profile));
    }
    if name.eq_ignore_ascii_case(GENERAL_PROFILE) {
        return Ok(None);
    }
    Err(profile_names(profiles).join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profiles_load_cleanly() {
        assert!(Profile::named("frontend").is_some());
        assert!(Profile::named("backend").is_some());
        assert!(Profile::named("data").is_some());
        assert!(Profile::named("devops").is_some());
        assert!(Profile::named("nonexistent").is_none());
    }

    fn profile(name: &str) -> Profile {
        Profile {
            name: name.into(),
            display_name: name.into(),
            tracked_skills: vec![],
            requirements: vec![],
        }
    }

    #[test]
    fn general_selects_no_profile_and_is_listed_once() {
        let profiles = [profile("frontend")];
        assert!(matches!(resolve_in(&profiles, "General"), Ok(None)));
        assert_eq!(profile_names(&profiles), vec!["general", "frontend"]);
        assert_eq!(
            resolve_in(&profiles, "chef").unwrap_err(),
            "general, frontend"
        );
    }

    #[test]
    fn a_configured_general_profile_takes_precedence() {
        let profiles = [profile("general"), profile("frontend")];
        let resolved = resolve_in(&profiles, "general").unwrap();
        assert_eq!(resolved.map(|p| p.name), Some("general".to_string()));
        assert_eq!(profile_names(&profiles), vec!["general", "frontend"]);
    }
}
