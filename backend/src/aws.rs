#[derive(serde::Serialize, PartialEq, Debug)]
pub struct AwsOut {
    pub profiles: Vec<String>,
}

pub fn parse_profiles(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) else {
            continue;
        };
        let Some(profile) = name.trim().strip_prefix("profile ").map(str::trim) else {
            continue;
        };
        if is_production(profile) {
            continue;
        }
        if !profile.is_empty() && !out.iter().any(|p| p == profile) {
            out.push(profile.to_string());
        }
    }
    out
}

fn is_production(profile: &str) -> bool {
    const WORDS: [&str; 3] = ["production", "prod", "prd"];
    profile.split(['-', '_', '.']).any(|t| WORDS.iter().any(|w| t.eq_ignore_ascii_case(w)))
}

pub fn list_profiles(path: &std::path::Path) -> AwsOut {
    let profiles = std::fs::read_to_string(path).map(|t| parse_profiles(&t)).unwrap_or_default();
    AwsOut { profiles }
}

pub fn is_known(profiles: &[String], name: &str) -> bool {
    profiles.iter().any(|p| p == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_profiles_are_listed_but_default_is_not() {
        let cfg = "\
[default]
region = ap-northeast-1

[profile example-dev-admin]
sso_session = example
region = ap-northeast-1
";
        assert_eq!(parse_profiles(cfg), vec!["example-dev-admin"]);
    }

    #[test]
    fn production_profiles_are_not_candidates() {
        let cfg = "\
[profile example-dev-admin]
[profile example-prod-admin]
";
        assert_eq!(parse_profiles(cfg), vec!["example-dev-admin"]);
    }

    #[test]
    fn short_production_aliases_and_other_separators_are_dropped_too() {
        let cfg = "\
[profile example-prd-admin]
[profile foo-prod]
[profile EXAMPLE-PRD-Admin]
[profile app_production_admin]
[profile foo.prod]
";
        assert_eq!(parse_profiles(cfg), Vec::<String>::new());
    }

    #[test]
    fn names_merely_containing_prod_are_kept() {
        let cfg = "\
[profile reproduction-test]
[profile prodigy]
[profile product-catalog-dev]
";
        assert_eq!(parse_profiles(cfg), vec!["reproduction-test", "prodigy", "product-catalog-dev"]);
    }

    #[test]
    fn non_profile_sections_are_not_candidates() {
        let cfg = "\
[sso-session example]
sso_start_url = https://example.com/start

[services my-services]
s3 =

[profile example-admin]
";
        assert_eq!(parse_profiles(cfg), vec!["example-admin"]);
    }

    #[test]
    fn whitespace_comments_and_duplicates_do_not_leak_into_candidates() {
        let cfg = "\
# [profile commented-out]
;[profile also-commented]
  [profile  spaced  ]
[profile spaced]
region = ap-northeast-1
";
        assert_eq!(parse_profiles(cfg), vec!["spaced"]);
    }

    #[test]
    fn a_missing_config_yields_no_candidates() {
        let out = list_profiles(std::path::Path::new("/nonexistent/aws/config"));
        assert_eq!(out, AwsOut { profiles: Vec::new() });
    }

    #[test]
    fn only_an_exact_profile_name_is_accepted() {
        let profiles = vec!["example-admin".to_string(), "example-dev-admin".to_string()];
        assert!(is_known(&profiles, "example-dev-admin"));
        assert!(!is_known(&profiles, "example-dev"));
        assert!(!is_known(&profiles, "example-dev-admin; id"));
        assert!(!is_known(&profiles, ""));
    }
}
