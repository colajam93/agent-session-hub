pub fn args(shell: &str, title: &str, inner: &str) -> Vec<String> {
    vec![
        format!("--title-placeholder={title}"),
        "-e".into(),
        shell.into(),
        "-ic".into(),
        inner.into(),
    ]
}
