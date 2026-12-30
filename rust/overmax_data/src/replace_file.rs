//! 파일 내용을 통째로 바꾸는 함수 하나. 설정, 내려받은 캐시, 추천 결과가 함께 쓴다.

use std::path::Path;

/// 옆에 다 쓴 뒤 이름을 바꾼다. 쓰다가 실패하면 옛 파일이 그대로 남는다.
pub(crate) fn replace_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = Path::new(&tmp);
    std::fs::write(tmp, bytes)?;
    if let Err(e) = std::fs::rename(tmp, path) {
        // Windows는 읽기 전용 파일 위로 이름을 바꾸지 못한다. 지우는 것은 된다.
        let _ = std::fs::remove_file(path);
        std::fs::rename(tmp, path).map_err(|_| e)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::replace_file;

    #[test]
    fn replaces_normal_and_read_only_files_and_leaves_no_temp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/x.json");
        replace_file(&path, b"1").unwrap();
        replace_file(&path, b"2").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"2");

        let mut perm = std::fs::metadata(&path).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&path, perm).unwrap();
        replace_file(&path, b"3").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"3");
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }
}
