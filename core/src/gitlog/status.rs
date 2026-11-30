//! `git status --porcelain=v2 -z --branch` parsed strictly by position. Paths may hold any byte
//! but NUL, so only NUL splits records and a path is always the last field of its record.
use super::parse::FileStatus;

pub const UNTRACKED_LIMIT: usize = 500;

/// Global options come before `status`; `Runner::exec` puts its own `-c` pairs in front.
pub const STATUS_ARGS: &[&str] = &["--no-optional-locks", "-c", "core.fsmonitor=false", "status", "--porcelain=v2", "-z", "--branch", "--no-ahead-behind", "--untracked-files=all", "--renames"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Staged,
    Unstaged,
    Untracked,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    pub stage: Stage,
    pub path: String,
    pub status: FileStatus,
    pub conflict: Option<String>,
    pub submodule: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CheckoutStatus {
    pub head: Option<String>,
    pub branch: Option<String>,
    pub entries: Vec<StatusEntry>,
    pub more_untracked: usize,
}

const BAD: &str = "Unexpected output from git status";

fn bad<T>() -> Result<T, String> {
    Err(BAD.to_string())
}

/// `from` is the original path of a `2` record; a rename or copy letter needs it.
fn letter(c: char, from: Option<&str>) -> Result<FileStatus, String> {
    match (c, from) {
        ('M', _) => Ok(FileStatus::Modified),
        ('T', _) => Ok(FileStatus::TypeChanged),
        ('A', _) => Ok(FileStatus::Added),
        ('D', _) => Ok(FileStatus::Deleted),
        ('R', Some(f)) => Ok(FileStatus::Renamed { from: f.to_string() }),
        ('C', Some(f)) => Ok(FileStatus::Copied { from: f.to_string() }),
        _ => bad(),
    }
}

/// The path of a `1`, `2` or `u` record; an empty one is malformed.
fn path_of(f: &str) -> Result<String, String> {
    if f.is_empty() {
        bad()
    } else {
        Ok(f.to_string())
    }
}

fn xy(field: &str) -> Result<(char, char), String> {
    let mut c = field.chars();
    match (c.next(), c.next(), c.next()) {
        (Some(x), Some(y), None) => Ok((x, y)),
        _ => bad(),
    }
}

pub fn parse_status(out: &str, untracked_limit: usize) -> Result<CheckoutStatus, String> {
    let mut st = CheckoutStatus::default();
    // Every record ends in NUL, so output that does not was cut short.
    if !out.is_empty() && !out.ends_with('\0') {
        return bad();
    }
    let mut toks = out.split('\0').collect::<Vec<_>>();
    toks.pop();
    let mut it = toks.into_iter();
    let mut kept_untracked = 0usize;
    while let Some(rec) = it.next() {
        let mut head = rec.chars();
        let (kind, sep) = (head.next(), head.next());
        if sep != Some(' ') {
            return bad();
        }
        match kind {
            Some('#') => {
                if let Some(v) = rec.strip_prefix("# branch.oid ") {
                    st.head = if v == "(initial)" { None } else { Some(v.to_string()) };
                } else if let Some(v) = rec.strip_prefix("# branch.head ") {
                    st.branch = if v == "(detached)" { None } else { Some(v.to_string()) };
                }
            }
            Some('!') => {}
            Some('?') => {
                let path = path_of(&rec[2..])?;
                if kept_untracked < untracked_limit {
                    kept_untracked += 1;
                    st.entries.push(StatusEntry { stage: Stage::Untracked, path, status: FileStatus::Added, conflict: None, submodule: false });
                } else {
                    st.more_untracked += 1;
                }
            }
            Some('1') => {
                let f: Vec<&str> = rec.splitn(9, ' ').collect();
                if f.len() != 9 {
                    return bad();
                }
                let (x, y) = xy(f[1])?;
                let sub = f[2].starts_with('S');
                let path = path_of(f[8])?;
                if x != '.' {
                    st.entries.push(StatusEntry { stage: Stage::Staged, path: path.clone(), status: letter(x, None)?, conflict: None, submodule: sub });
                }
                if y != '.' {
                    st.entries.push(StatusEntry { stage: Stage::Unstaged, path, status: letter(y, None)?, conflict: None, submodule: sub });
                }
            }
            Some('2') => {
                let f: Vec<&str> = rec.splitn(10, ' ').collect();
                if f.len() != 10 {
                    return bad();
                }
                let from = match it.next() {
                    Some(o) => path_of(o)?,
                    None => return bad(),
                };
                let (x, y) = xy(f[1])?;
                let sub = f[2].starts_with('S');
                let path = path_of(f[9])?;
                // The rename or copy is on whichever side carries R/C; the other side is a
                // plain letter, or `.` for nothing on that side.
                if x != '.' {
                    st.entries.push(StatusEntry { stage: Stage::Staged, path: path.clone(), status: letter(x, Some(&from))?, conflict: None, submodule: sub });
                }
                if y != '.' {
                    let from = if matches!(x, 'R' | 'C') { None } else { Some(from.as_str()) };
                    st.entries.push(StatusEntry { stage: Stage::Unstaged, path, status: letter(y, from)?, conflict: None, submodule: sub });
                }
            }
            Some('u') => {
                let f: Vec<&str> = rec.splitn(11, ' ').collect();
                if f.len() != 11 {
                    return bad();
                }
                xy(f[1])?;
                st.entries.push(StatusEntry { stage: Stage::Conflicted, path: path_of(f[10])?, status: FileStatus::Modified, conflict: Some(f[1].to_string()), submodule: f[2].starts_with('S') });
            }
            _ => return bad(),
        }
    }
    Ok(st)
}
