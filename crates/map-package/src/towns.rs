//! Auto-discovery of `towns/**/*.toml`, human conflict decisions, and
//! hostile-safe `.tar.gz` package extraction.

use crate::rules::MAX_TOTAL;
use flate2::read::GzDecoder;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Town {
    /// Relative path under `towns/` without `.toml` (e.g. `ch` or `ch/zh/zurich`).
    pub id: String,
    pub repository: String,
    pub pin: Pin,
}

/// What of a repository is on the map.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pin {
    /// Exactly what a person reviewed.
    Commit(String),
    /// Whatever the branch holds, without a review. Only for [`FOLLOWED_OWNER`].
    Branch(String),
}

/// Whose repositories may name a `branch`: this map's owner. Everybody else's
/// packages change only through a pull request with a new commit.
const FOLLOWED_OWNER: &str = "denysvitali";

/// Discovers and validates all `towns/**/*.toml` under `root/towns` (or `root` if named `towns`).
pub fn discover(root: &Path) -> Result<Vec<Town>, String> {
    let dir = if root.file_name().is_some_and(|n| n == "towns") { root.to_path_buf() } else { root.join("towns") };
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let meta = fs::symlink_metadata(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("{}: must be a plain folder", dir.display()));
    }

    let mut towns = Vec::new();
    collect_towns(&dir, "", 0, &mut towns)?;
    towns.sort_by(|a, b| a.id.cmp(&b.id));

    let mut seen_repos = BTreeSet::new();
    for t in &towns {
        if !seen_repos.insert((t.repository.to_ascii_lowercase(), t.pin.clone())) {
            let (Pin::Commit(pin) | Pin::Branch(pin)) = &t.pin;
            return Err(format!("towns/{}.toml: duplicate repository and version ({} @ {pin})", t.id, t.repository));
        }
    }
    Ok(towns)
}

fn is_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn collect_towns(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<Town>) -> Result<(), String> {
    if depth > 4 {
        return Err(format!("{}: folder nesting deeper than 4 levels under towns/", dir.display()));
    }
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let ft = entry.file_type().map_err(|e| format!("{}: {e}", path.display()))?;
        if ft.is_symlink() {
            return Err(format!("{}: symlinks are not allowed in towns/", path.display()));
        }
        if ft.is_dir() {
            if !is_segment(&name) {
                return Err(format!("{}: invalid folder name in towns/", path.display()));
            }
            collect_towns(&path, &format!("{prefix}{name}/"), depth + 1, out)?;
        } else if ft.is_file() {
            let Some(stem) = name.strip_suffix(".toml").filter(|s| is_segment(s)) else {
                return Err(format!("{}: only <place>.toml files belong in towns/", path.display()));
            };
            let id = format!("{prefix}{stem}");
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.push(parse_town(&id, &text)?);
        } else {
            return Err(format!("{}: unsupported entry in towns/", path.display()));
        }
    }
    Ok(())
}

/// Strictly parses `repository = "https://github.com/<owner>/<repo>"` and either
/// `commit = "<40 hex>"` or, for [`FOLLOWED_OWNER`], `branch = "<name>"`.
pub fn parse_town(id: &str, text: &str) -> Result<Town, String> {
    let pairs = parse_flat_toml(&format!("towns/{id}.toml"), text)?;
    let mut repository = None;
    let mut commit = None;
    let mut branch = None;
    for (k, v) in pairs {
        match k.as_str() {
            "repository" => {
                if repository.replace(v).is_some() {
                    return Err(format!("towns/{id}.toml: duplicate \"repository\""));
                }
            }
            "commit" => {
                if commit.replace(v).is_some() {
                    return Err(format!("towns/{id}.toml: duplicate \"commit\""));
                }
            }
            "branch" => {
                if branch.replace(v).is_some() {
                    return Err(format!("towns/{id}.toml: duplicate \"branch\""));
                }
            }
            other => return Err(format!("towns/{id}.toml: unknown key \"{other}\" (expected repository and commit)")),
        }
    }
    let repo = repository.ok_or_else(|| format!("towns/{id}.toml: missing \"repository\""))?;

    let valid_repo = repo.strip_prefix("https://github.com/").is_some_and(|rest| {
        let mut parts = rest.split('/');
        match (parts.next(), parts.next(), parts.next()) {
            (Some(owner), Some(name), None) => is_segment(owner) && is_segment(name) && !name.ends_with(".git"),
            _ => false,
        }
    });
    if !valid_repo {
        return Err(format!(
            "towns/{id}.toml: \"repository\" must be \"https://github.com/<owner>/<repo>\" without a trailing slash"
        ));
    }
    let pin = match (commit, branch) {
        (Some(sha), None) => {
            if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
                return Err(format!("towns/{id}.toml: \"commit\" must be a full 40-character lowercase hex SHA"));
            }
            Pin::Commit(sha)
        }
        (None, Some(name)) => {
            if repo.split('/').nth(3) != Some(FOLLOWED_OWNER) {
                return Err(format!("towns/{id}.toml: only {FOLLOWED_OWNER}'s own repositories may follow a \"branch\". Give the \"commit\" to show"));
            }
            if name.starts_with('-') || !name.split('/').all(is_segment) {
                return Err(format!("towns/{id}.toml: \"branch\" is not a plain branch name"));
            }
            Pin::Branch(name)
        }
        (None, None) => return Err(format!("towns/{id}.toml: missing \"commit\"")),
        (Some(_), Some(_)) => return Err(format!("towns/{id}.toml: give \"commit\" or \"branch\", not both")),
    };
    Ok(Town { id: id.to_owned(), repository: repo, pin })
}

/// Parses optional human conflict overrides (`"<feature_or_same_id>" = "<town_id_or_gone>"`).
pub fn parse_decisions(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (k, v) in parse_flat_toml("decisions.toml", text)? {
        if out.insert(k.clone(), v).is_some() {
            return Err(format!("decisions.toml: duplicate decision for \"{k}\""));
        }
    }
    Ok(out)
}

fn parse_flat_toml(where_in: &str, text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = strip_toml_comment(raw)?.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            return Err(format!("{where_in}:{line_no}: expected key = \"value\""));
        };
        let key = unquote_key(lhs.trim()).ok_or_else(|| format!("{where_in}:{line_no}: invalid key"))?;
        let val =
            unquote_string(rhs.trim()).ok_or_else(|| format!("{where_in}:{line_no}: value must be a quoted string"))?;
        out.push((key, val));
    }
    Ok(out)
}

fn strip_toml_comment(line: &str) -> Result<&str, String> {
    let mut in_str = false;
    let mut escaped = false;
    for (i, b) in line.bytes().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b'#' {
            return Ok(&line[..i]);
        }
    }
    if in_str {
        Err("unterminated string literal".into())
    } else {
        Ok(line)
    }
}

fn unquote_key(s: &str) -> Option<String> {
    if s.starts_with('"') {
        unquote_string(s)
    } else if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.:/".contains(&b)) {
        Some(s.to_owned())
    } else {
        None
    }
}

fn unquote_string(s: &str) -> Option<String> {
    let inner = s.strip_prefix('"')?.strip_suffix('"')?;
    if inner.contains('\\') || inner.chars().any(char::is_control) {
        return None;
    }
    Some(inner.to_owned())
}

fn is_allowed_package_path(rel: &str) -> bool {
    if rel == "manifest.json" || rel == "features.jsonl" {
        return true;
    }
    let Some(rest) = rel.strip_prefix("models/").and_then(|s| s.strip_suffix(".glb")) else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    (1..=4).contains(&parts.len()) && parts.iter().all(|p| is_segment(p))
}

/// Hostile-safe `.tar.gz` extractor for GitHub commit archives.
///
/// Strips the single top-level `<repo>-<sha>/` directory, ignores non-package
/// files (`README.md`, `preview.png`, etc.), rejects symlinks and traversal,
/// bounds decompressed bytes to [`MAX_TOTAL`], and extracts only
/// `manifest.json`, `features.jsonl`, and `models/**/*.glb`.
pub fn unpack_tar_gz(archive: &[u8], dest: &Path) -> Result<usize, String> {
    if archive.len() as u64 > MAX_TOTAL {
        return Err("archive exceeds 500 MB limit".into());
    }
    fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;

    let mut decoder = GzDecoder::new(archive).take(MAX_TOTAL + 1024 * 1024);
    let mut total_extracted: u64 = 0;
    let mut files_written: usize = 0;
    let mut pending_pax_path: Option<String> = None;
    let mut pending_gnu_path: Option<String> = None;

    loop {
        let mut hdr = [0u8; 512];
        let read = read_full(&mut decoder, &mut hdr)?;
        if read == 0 || hdr.iter().all(|&b| b == 0) {
            break;
        }
        if read < 512 {
            return Err("truncated tar header".into());
        }
        verify_tar_checksum(&hdr)?;

        let size = parse_tar_octal(&hdr[124..136])?;
        let typeflag = hdr[156];

        // PAX extended header ('x' or 'g') or GNU longname ('L')
        if matches!(typeflag, b'x' | b'g' | b'L') {
            if size > 65_536 {
                return Err("oversized tar extended header".into());
            }
            let mut ext = vec![0u8; size as usize];
            if read_full(&mut decoder, &mut ext)? < ext.len() {
                return Err("truncated tar extended header".into());
            }
            skip_tar_padding(&mut decoder, size)?;
            if typeflag == b'x' {
                if let Some(p) = parse_pax_path(&ext) {
                    pending_pax_path = Some(p);
                }
            } else if typeflag == b'L' {
                let end = ext.iter().position(|&b| b == 0).unwrap_or(ext.len());
                pending_gnu_path = Some(String::from_utf8_lossy(&ext[..end]).into_owned());
            }
            continue;
        }

        let raw_path =
            pending_pax_path.take().or_else(|| pending_gnu_path.take()).unwrap_or_else(|| parse_ustar_path(&hdr));

        // Reject symlinks, hardlinks, devices, FIFOs if they point inside package paths
        if !matches!(typeflag, 0 | b'0' | b'5') {
            if let Some(rel) = strip_archive_root(&raw_path) {
                if is_allowed_package_path(&rel) {
                    return Err(format!("{rel}: symlinks and special files are not allowed"));
                }
            }
            skip_tar_entry(&mut decoder, size)?;
            continue;
        }

        if typeflag == b'5' {
            skip_tar_entry(&mut decoder, size)?;
            continue;
        }

        let Some(rel) = strip_archive_root(&raw_path).filter(|r| is_allowed_package_path(r)) else {
            skip_tar_entry(&mut decoder, size)?;
            continue;
        };

        total_extracted = total_extracted.saturating_add(size);
        if total_extracted > MAX_TOTAL {
            return Err("unpacked package exceeds 500 MB limit".into());
        }

        let mut buf = vec![0u8; size as usize];
        if read_full(&mut decoder, &mut buf)? < buf.len() {
            return Err(format!("{rel}: truncated tar entry"));
        }
        skip_tar_padding(&mut decoder, size)?;

        let target = dest.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&target, &buf).map_err(|e| format!("{}: {e}", target.display()))?;
        files_written += 1;
    }

    if files_written == 0 {
        return Err("archive contained no package files (manifest.json, features.jsonl)".into());
    }
    Ok(files_written)
}

fn strip_archive_root(raw: &str) -> Option<String> {
    let trimmed = raw.trim_start_matches("./");
    let (_, rest) = trimmed.split_once('/')?;
    if rest.is_empty() {
        return None;
    }
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.starts_with('.')) {
        return None;
    }
    Some(parts.join("/"))
}

fn parse_ustar_path(hdr: &[u8; 512]) -> String {
    let cstr = |slice: &[u8]| {
        let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
        String::from_utf8_lossy(&slice[..end]).into_owned()
    };
    let name = cstr(&hdr[0..100]);
    let is_ustar = &hdr[257..262] == b"ustar";
    let prefix = if is_ustar { cstr(&hdr[345..500]) } else { String::new() };
    if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    }
}

fn parse_pax_path(ext: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(ext).ok()?;
    let mut rest = text;
    while !rest.is_empty() {
        let (len_str, after_space) = rest.split_once(' ')?;
        let record_len: usize = len_str.parse().ok()?;
        if record_len <= len_str.len() + 1 || record_len > rest.len() {
            return None;
        }
        let body = &after_space[..record_len - len_str.len() - 1];
        let body = body.strip_suffix('\n').unwrap_or(body);
        if let Some(path) = body.strip_prefix("path=") {
            return Some(path.to_owned());
        }
        rest = &rest[record_len..];
    }
    None
}

fn verify_tar_checksum(hdr: &[u8; 512]) -> Result<(), String> {
    let stored = parse_tar_octal(&hdr[148..156])?;
    let unsigned_sum: u64 =
        hdr.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { 32u64 } else { u64::from(b) }).sum();
    let signed_sum: i64 =
        hdr.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { 32i64 } else { i64::from(b as i8) }).sum();
    if stored == unsigned_sum || stored as i64 == signed_sum {
        Ok(())
    } else {
        Err("corrupt tar header checksum".into())
    }
}

fn parse_tar_octal(field: &[u8]) -> Result<u64, String> {
    if !field.is_empty() && (field[0] & 0x80) != 0 {
        // Base-256 GNU binary size encoding
        let mut val: u64 = u64::from(field[0] & 0x7f);
        for &b in &field[1..] {
            val = val.checked_shl(8).and_then(|v| v.checked_add(u64::from(b))).ok_or("tar size overflow")?;
        }
        return Ok(val);
    }
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    let s = std::str::from_utf8(&field[..end]).map_err(|_| "invalid tar octal")?.trim();
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).map_err(|_| format!("invalid tar octal {s:?}"))
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> Result<usize, String> {
    let mut off = 0;
    while off < buf.len() {
        match r.read(&mut buf[off..]) {
            Ok(0) => break,
            Ok(n) => off += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("archive read error: {e}")),
        }
    }
    Ok(off)
}

fn skip_tar_padding(r: &mut impl Read, size: u64) -> Result<(), String> {
    let pad = ((512 - (size % 512)) % 512) as usize;
    if pad > 0 {
        let mut scratch = [0u8; 512];
        let _ = read_full(r, &mut scratch[..pad])?;
    }
    Ok(())
}

fn skip_tar_entry(r: &mut impl Read, size: u64) -> Result<(), String> {
    let total = size.checked_add((512 - (size % 512)) % 512).ok_or("tar size overflow")?;
    let mut left = total;
    let mut scratch = [0u8; 8192];
    while left > 0 {
        let want = (left as usize).min(scratch.len());
        let got = read_full(r, &mut scratch[..want])?;
        if got == 0 {
            return Err("truncated tar archive while skipping entry".into());
        }
        left -= got as u64;
    }
    Ok(())
}
