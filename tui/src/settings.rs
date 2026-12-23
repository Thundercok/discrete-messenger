//! Settings from the environment. Each one is `DM_<NAME>`, or the older `AIO_<NAME>` when the
//! new one is not set, so settings made before the rename keep working.

/// `DM_{name}` if set and not empty, else `AIO_{name}`.
pub fn var(name: &str) -> Option<String> {
    std::env::var(format!("DM_{name}"))
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var(format!("AIO_{name}")).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_names_win_and_old_names_still_work() {
        std::env::remove_var("DM_SETTINGS_TEST_A");
        std::env::set_var("AIO_SETTINGS_TEST_A", "1");
        assert_eq!(var("SETTINGS_TEST_A").as_deref(), Some("1"));

        std::env::set_var("DM_SETTINGS_TEST_B", "new");
        std::env::set_var("AIO_SETTINGS_TEST_B", "old");
        assert_eq!(var("SETTINGS_TEST_B").as_deref(), Some("new"));

        std::env::set_var("DM_SETTINGS_TEST_C", "");
        std::env::set_var("AIO_SETTINGS_TEST_C", "old");
        assert_eq!(var("SETTINGS_TEST_C").as_deref(), Some("old"));

        assert_eq!(var("SETTINGS_TEST_UNSET"), None);
    }
}
