//! Explicit system opens of absolute transcript file links, after device checking.
use std::path::{Component, Path, PathBuf};

pub fn absolute(path: &str) -> Result<PathBuf, String> {
    let path_ref = Path::new(path);
    if !path_ref.is_absolute()
        || path.chars().any(char::is_control)
        || path_ref.components().any(|part| matches!(part, Component::ParentDir))
    {
        return Err("That path can't be used".into());
    }
    path_ref.canonicalize().map_err(|_| "That file isn't there any more".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn absolute_links_can_open_outside_the_chat_without_accepting_traversal() {
        let path = std::env::temp_dir().join(format!("zeron-transcript-file-{}", std::process::id()));
        std::fs::write(&path, "a report").unwrap();
        assert_eq!(super::absolute(path.to_str().unwrap()).unwrap(), path.canonicalize().unwrap());
        assert!(super::absolute("relative.md").is_err());
        assert!(super::absolute("/tmp/../etc/hosts").is_err());
        assert!(super::absolute("/tmp/report\n.md").is_err());
        std::fs::remove_file(path).unwrap();
    }
}
