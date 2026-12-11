use serde::Deserialize;
use std::sync::LazyLock;

const DEFAULT_PROFILES_TOML: &str = include_str!("../data/profiles.toml");

#[derive(Debug, Clone, Deserialize)]
struct ProfilesFile {
    profiles: Vec<Profile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub name: String,
    pub display_name: String,
    #[serde(default)]
    pub tracked_skills: Vec<String>,
    #[serde(default)]
    pub requirements: Vec<ProfileRequirement>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProfileRequirement {
    pub label: String,
    #[serde(default)]
    pub any_skill: Vec<String>,
    #[serde(default)]
    pub any_category: Vec<String>,
}

static BUILTIN_PROFILES: LazyLock<Vec<Profile>> = LazyLock::new(|| {
    toml::from_str::<ProfilesFile>(DEFAULT_PROFILES_TOML)
        .expect("built-in data/profiles.toml must be valid TOML")
        .profiles
});

impl Profile {
    pub fn named(name: &str) -> Option<Self> {
        BUILTIN_PROFILES
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .cloned()
    }

    pub fn matches_skill(&self, skill_name: &str) -> bool {
        self.tracked_skills.iter().any(|s| s == skill_name)
    }
}

pub fn available_profile_names() -> Vec<&'static str> {
    let mut names = vec!["general"];
    names.extend(BUILTIN_PROFILES.iter().map(|p| p.name.as_str()));
    names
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
}
