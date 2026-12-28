//! Reading what the system prints: `/proc/<pid>/stat`, `/proc/meminfo`,
//! `vm_stat`, `ps` and `df`.

use super::ProcessUse;

/// One line of `/proc/<pid>/stat`. The command name sits in parentheses and
/// may itself hold spaces and parentheses, so the fields are counted from the
/// last `)`.
pub fn parse_proc_stat(line: &str, page_size: u64, ticks_per_sec: f64) -> Option<ProcessUse> {
    let pid: i64 = line.split_whitespace().next()?.parse().ok()?;
    let rest = &line[line.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // After the name: state(3) ppid(4) pgrp(5) ... utime(14) stime(15)
    // cutime(16) cstime(17) ... starttime(22) ... rss(24), counted from 1 for
    // the pid.
    let field = |n: usize| -> Option<i64> { fields.get(n - 3)?.parse().ok() };
    let ticks = |a: usize, b: usize| -> Option<f64> {
        Some((field(a)?.max(0) + field(b)?.max(0)) as f64 / ticks_per_sec)
    };
    Some(ProcessUse {
        pid,
        start: field(22)?.max(0) as u64,
        ppid: field(4)?,
        pgrp: field(5)?,
        rss_bytes: (field(24)?.max(0) as u64).saturating_mul(page_size),
        own_cpu_secs: ticks(14, 15)?,
        children_cpu_secs: ticks(16, 17)?,
    })
}

/// `MemTotal` and `MemAvailable` from `/proc/meminfo`, in bytes.
pub fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let mut total = None;
    let mut available = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next();
        let kib = parts.next().and_then(|value| value.parse::<u64>().ok());
        match key {
            Some("MemTotal:") => total = kib.map(|k| k * 1024),
            Some("MemAvailable:") => available = kib.map(|k| k * 1024),
            _ => {}
        }
    }
    Some((total?, available?))
}

/// Free plus inactive pages from macOS `vm_stat`, in bytes: what the kernel
/// can hand out without swapping much.
pub fn parse_vm_stat(text: &str) -> Option<u64> {
    let page_size: u64 = text
        .lines()
        .next()?
        .split("page size of")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |name: &str| -> Option<u64> {
        text.lines()
            .find(|line| line.trim_start().starts_with(name))?
            .split(':')
            .nth(1)?
            .trim()
            .trim_end_matches('.')
            .parse()
            .ok()
    };
    Some((pages("Pages free")? + pages("Pages inactive")?) * page_size)
}

/// `ps`'s cumulative CPU time: `[[dd-]hh:]mm:ss[.ss]`, in seconds.
pub fn parse_ps_time(text: &str) -> Option<f64> {
    let (days, clock) = match text.split_once('-') {
        Some((days, clock)) => (days.parse::<f64>().ok()?, clock),
        None => (0.0, text),
    };
    let mut seconds = 0.0;
    for part in clock.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(days * 86_400.0 + seconds)
}

/// The output of `ps -A -o pid=,ppid=,pgid=,rss=,time=`; `rss` is in KiB.
pub fn parse_ps(text: &str) -> Vec<ProcessUse> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 5 {
                return None;
            }
            Some(ProcessUse {
                pid: fields[0].parse().ok()?,
                start: 0,
                ppid: fields[1].parse().ok()?,
                pgrp: fields[2].parse().ok()?,
                rss_bytes: fields[3].parse::<u64>().ok()?.saturating_mul(1024),
                own_cpu_secs: parse_ps_time(fields[4])?,
                children_cpu_secs: 0.0,
            })
        })
        .collect()
}

/// Total and available bytes of the filesystem `df -Pk` describes. The
/// device and the mount point may hold spaces, so the numbers are found as
/// the three in a row before the capacity percentage.
pub fn parse_df(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().nth(1)?;
    let fields: Vec<&str> = line.split_whitespace().collect();
    let at = fields.iter().position(|field| {
        field.ends_with('%') && field[..field.len() - 1].parse::<u64>().is_ok()
    })?;
    if at < 3 {
        return None;
    }
    let number = |index: usize| fields[index].parse::<u64>().ok();
    let total = number(at - 3)?;
    let available = number(at - 1)?;
    Some((total * 1024, available * 1024))
}
