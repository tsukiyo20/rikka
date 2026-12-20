use super::{Distribution, RATES, Result, Row};
use std::{
    fmt::Write,
    fs,
    io::{BufRead, BufReader},
    path::Path,
};

fn direction(client: bool) -> &'static str {
    if client {
        "client_to_host"
    } else {
        "host_to_client"
    }
}

fn trials(rows: &[Row]) -> String {
    let mut csv = String::from(
        "round,direction,target_hz,duration_s,missing_pct,relative_age_p99_ms,tx_cpu_pct,rx_cpu_pct,tx_udp_bytes_per_sec,buttons,keys",
    );
    for prefix in ["enqueue", "arrival", "applied"] {
        for field in [
            "count",
            "hz",
            "p50_ms",
            "p95_ms",
            "p99_ms",
            "p999_ms",
            "max_ms",
            "short_pct",
            "over4",
            "over8",
            "over16",
        ] {
            write!(csv, ",{prefix}_{field}").unwrap();
        }
    }
    csv.push('\n');
    let optional = |n: Option<f64>| n.map_or_else(String::new, |v| format!("{v:.3}"));
    for row in rows {
        let (s, r) = (&row.sender, &row.receiver);
        write!(
            csv,
            "{},{},{},{},{:.6},{:.6},{},{},{:.1},{},{}",
            row.round,
            direction(row.client_tx),
            row.hz,
            row.seconds,
            100. * (1. - r.arrival.count as f64 / s.enqueue.count as f64),
            r.age99,
            optional(s.cpu),
            optional(r.cpu),
            s.udp_bytes_per_sec,
            r.buttons,
            r.keys
        )
        .unwrap();
        for d in [&s.enqueue, &r.arrival, &r.applied] {
            let Distribution {
                count,
                hz,
                p50,
                p95,
                p99,
                p999,
                max,
                short_pct,
                over4,
                over8,
                over16,
            } = d;
            write!(csv,",{count},{hz:.3},{p50:.6},{p95:.6},{p99:.6},{p999:.6},{max:.6},{short_pct:.5},{over4},{over8},{over16}").unwrap();
        }
        csv.push('\n');
    }
    csv
}

fn med(mut a: Vec<f64>) -> f64 {
    a.sort_unstable_by(f64::total_cmp);
    (a[(a.len() - 1) / 2] + a[a.len() / 2]) / 2.
}

fn summary(rows: &[Row]) -> String {
    let mut csv = String::from(
        "direction,target_hz,rounds,median_enqueue_hz,median_arrival_hz,median_applied_hz,median_relative_age_p99_ms,median_applied_p99_ms,median_applied_p999_ms,worst_applied_gap_ms,median_applied_short_pct,missing_total,over4_total,over8_total,over16_total,median_udp_kB_s\n",
    );
    for client in [true, false] {
        for hz in RATES {
            let a: Vec<_> = rows
                .iter()
                .filter(|r| r.hz == hz && r.client_tx == client)
                .collect();
            if a.is_empty() {
                continue;
            }
            let m = |f: fn(&Row) -> f64| med(a.iter().map(|r| f(r)).collect());
            let sum = |f: fn(&Row) -> usize| a.iter().map(|r| f(r)).sum::<usize>();
            let worst = a.iter().map(|r| r.receiver.applied.max).fold(0., f64::max);
            writeln!(
                csv,
                "{},{hz},{},{:.3},{:.3},{:.3},{:.6},{:.6},{:.6},{worst:.6},{:.5},{},{},{},{},{:.3}",
                direction(client),
                a.len(),
                m(|r| r.sender.enqueue.hz),
                m(|r| r.receiver.arrival.hz),
                m(|r| r.receiver.applied.hz),
                m(|r| r.receiver.age99),
                m(|r| r.receiver.applied.p99),
                m(|r| r.receiver.applied.p999),
                m(|r| r.receiver.applied.short_pct),
                sum(|r| r.sender.enqueue.count - r.receiver.arrival.count),
                sum(|r| r.receiver.applied.over4),
                sum(|r| r.receiver.applied.over8),
                sum(|r| r.receiver.applied.over16),
                m(|r| r.sender.udp_bytes_per_sec) / 1000.
            )
            .unwrap();
        }
    }
    csv
}

pub fn export(path: &Path) -> Result<()> {
    if path.extension().is_none_or(|ext| ext != "jsonl") {
        return Err("expected a sweep .jsonl file".into());
    }
    let mut rows = Vec::new();
    let mut keys = std::collections::HashSet::new();
    for line in BufReader::new(fs::File::open(path)?).lines() {
        let row: Row = serde_json::from_str(&line?)?;
        if !RATES.contains(&row.hz)
            || !matches!(row.seconds, 1 | 15)
            || !(1..=3).contains(&row.round)
            || (row.seconds == 1 && row.round != 1)
            || rows.first().is_some_and(|x: &Row| x.seconds != row.seconds)
            || row.sender.enqueue.count != row.hz * row.seconds
            || row.receiver.arrival.count > row.sender.enqueue.count
            || row.receiver.applied.count > row.sender.enqueue.count
            || !keys.insert((row.round, row.hz, row.client_tx))
        {
            return Err("inconsistent sweep data".into());
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err("no completed stages".into());
    }
    let html = include_str!("sweep.html").replace("__ROWS__", &serde_json::to_string(&rows)?);
    fs::write(path.with_extension("csv"), trials(&rows))?;
    fs::write(path.with_extension("summary.csv"), summary(&rows))?;
    fs::write(path.with_extension("html"), html)?;
    println!("Report: {}", path.with_extension("html").display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn median_of_completed_rounds() {
        assert_eq!(med(vec![3., 1., 80.]), 3.);
        assert_eq!(med(vec![5., 1.]), 3.);
    }
}
