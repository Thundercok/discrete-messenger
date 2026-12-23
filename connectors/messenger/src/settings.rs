//! Settings from the environment: `DM_<NAME>`, or the older `AIO_<NAME>` when the new one is
//! not set, so settings made before the rename keep working.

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
        // SAFETY: names unique to this test; no other thread reads them.
        unsafe {
            std::env::remove_var("DM_CONN_SETTINGS_A");
            std::env::set_var("AIO_CONN_SETTINGS_A", "1");
            std::env::set_var("DM_CONN_SETTINGS_B", "new");
            std::env::set_var("AIO_CONN_SETTINGS_B", "old");
            std::env::set_var("DM_CONN_SETTINGS_C", "");
            std::env::set_var("AIO_CONN_SETTINGS_C", "old");
        }
        assert_eq!(var("CONN_SETTINGS_A").as_deref(), Some("1"));
        assert_eq!(var("CONN_SETTINGS_B").as_deref(), Some("new"));
        assert_eq!(var("CONN_SETTINGS_C").as_deref(), Some("old"));
        assert_eq!(var("CONN_SETTINGS_UNSET"), None);
    }
}
