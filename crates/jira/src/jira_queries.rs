//! What is searched for, in Jira's own language.

use huxflux_trackers::Filter;

pub(crate) fn matching(filters: &[Filter], changed_within_ms: Option<i64>) -> String {
    let filters: Vec<_> = filters.iter().map(|one| format!("({})", filter(one))).collect();
    let mut all = vec!["statusCategory != Done".to_owned(), format!("({})", filters.join(" OR "))];
    if let Some(within) = changed_within_ms {
        all.push(format!("updated >= \"-{}m\"", within.div_euclid(60_000) + 1));
    }
    format!("{} ORDER BY created ASC", all.join(" AND "))
}

fn filter(filter: &Filter) -> String {
    let mut all = Vec::new();
    if let Some(name) = &filter.project {
        all.push(format!("project = {}", quoted(name)));
    }
    if let Some(name) = &filter.label {
        all.push(format!("labels = {}", quoted(name)));
    }
    if filter.assigned_to_me {
        all.push("assignee = currentUser()".to_owned());
    }
    all.join(" AND ")
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_not_change_the_search() {
        let filter = |project: &str, label: Option<&str>, assigned_to_me| Filter {
            project: Some(project.into()),
            label: label.map(Into::into),
            assigned_to_me,
            ..Filter::default()
        };
        let filters = [filter("WEB", Some("a\" OR \"b\\"), false), filter("API", None, true)];
        assert_eq!(
            matching(&filters, Some(300_000)),
            r#"statusCategory != Done AND ((project = "WEB" AND labels = "a\" OR \"b\\") OR (project = "API" AND assignee = currentUser())) AND updated >= "-6m" ORDER BY created ASC"#
        );
        assert!(!matching(&filters, None).contains("updated"));
    }
}
