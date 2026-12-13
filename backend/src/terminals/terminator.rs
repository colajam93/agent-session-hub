pub fn args(shell: &str, title: &str, inner: &str) -> Vec<String> {
    vec![
        "--no-dbus".into(),
        format!("--title={title}"),
        "-x".into(),
        shell.into(),
        "-ic".into(),
        inner.into(),
    ]
}
