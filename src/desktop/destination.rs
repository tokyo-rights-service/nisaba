use super::placement;
use anyhow::{Context, Result, ensure};
use std::path::Path;
// A document must never alias a path that the application itself replaces.
pub(super) fn check_destination(path: &Path) -> Result<()> {
    if let Some(root) = placement::directory() {
        check_outside(&root, path)?;
    }
    Ok(())
}

pub(crate) fn check_outside(root: &Path, path: &Path) -> Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    let root = root.canonicalize()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    let file = parent.join(path.file_name().context(tr!(
        "ファイル名がありません",
        "Missing file name",
        "缺少文件名",
        "파일 이름이 없습니다"
    ))?);
    let reserved = |dir: &Path| {
        if let Ok(relative) = file.strip_prefix(dir) {
            let mut parts = relative.iter();
            let Some(first) = parts.next() else {
                return true;
            };
            return first.eq_ignore_ascii_case("recovery")
                || first.eq_ignore_ascii_case(super::bridge::instance::DIRECTORY)
                || super::settings::reserved(first)
                || (first.eq_ignore_ascii_case("window.json") && parts.next().is_none());
        }
        false
    };
    ensure!(
        !reserved(&root),
        tr!(
            "アプリの復元記録や設定ファイルは文書として扱えません",
            "Settings and recovery files cannot be opened as documents",
            "无法将应用的恢复记录和设置文件作为文档打开",
            "앱의 복구 기록 및 설정 파일은 문서로 열 수 없습니다"
        )
    );
    Ok(())
}
