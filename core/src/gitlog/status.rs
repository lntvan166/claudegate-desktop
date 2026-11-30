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

fn letter(c: char) -> Result<FileStatus, String> {
    match c {
        'M' => Ok(FileStatus::Modified),
        'T' => Ok(FileStatus::TypeChanged),
        'A' => Ok(FileStatus::Added),
        'D' => Ok(FileStatus::Deleted),
        _ => bad(),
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
    let mut toks = out.split('\0').collect::<Vec<_>>();
    if toks.last() == Some(&"") {
        toks.pop();
    }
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
                if kept_untracked < untracked_limit {
                    kept_untracked += 1;
                    st.entries.push(StatusEntry { stage: Stage::Untracked, path: rec[2..].to_string(), status: FileStatus::Added, conflict: None, submodule: false });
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
                if x != '.' {
                    st.entries.push(StatusEntry { stage: Stage::Staged, path: f[8].to_string(), status: letter(x)?, conflict: None, submodule: sub });
                }
                if y != '.' {
                    st.entries.push(StatusEntry { stage: Stage::Unstaged, path: f[8].to_string(), status: letter(y)?, conflict: None, submodule: sub });
                }
            }
            Some('2') => {
                let f: Vec<&str> = rec.splitn(10, ' ').collect();
                if f.len() != 10 {
                    return bad();
                }
                let from = match it.next() {
                    Some(o) => o.to_string(),
                    None => return bad(),
                };
                let (x, y) = xy(f[1])?;
                let sub = f[2].starts_with('S');
                let staged = match x {
                    'R' => FileStatus::Renamed { from },
                    'C' => FileStatus::Copied { from },
                    _ => return bad(),
                };
                st.entries.push(StatusEntry { stage: Stage::Staged, path: f[9].to_string(), status: staged, conflict: None, submodule: sub });
                if y != '.' {
                    st.entries.push(StatusEntry { stage: Stage::Unstaged, path: f[9].to_string(), status: letter(y)?, conflict: None, submodule: sub });
                }
            }
            Some('u') => {
                let f: Vec<&str> = rec.splitn(11, ' ').collect();
                if f.len() != 11 {
                    return bad();
                }
                xy(f[1])?;
                st.entries.push(StatusEntry { stage: Stage::Conflicted, path: f[10].to_string(), status: FileStatus::Modified, conflict: Some(f[1].to_string()), submodule: f[2].starts_with('S') });
            }
            _ => return bad(),
        }
    }
    Ok(st)
}
