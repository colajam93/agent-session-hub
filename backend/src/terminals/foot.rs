pub fn args(shell: &str, title: &str, inner: &str) -> Vec<String> {
    vec![
        format!("--title={title}"),
        "--".into(),
        shell.into(),
        "-ic".into(),
        inner.into(),
    ]
}
