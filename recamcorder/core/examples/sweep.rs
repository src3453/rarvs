//! Runs the engine with every value the "All parameters" window offers at its
//! limits and reports the ones that panic, fail, are slow, or make no
//! difference to the picture. The last can be right: many need another setting.
//!
//!   cargo run -p recam-core --example sweep --profile gmod

use rarvs_core::video::RgbFrame;
use recam_core::machine::Machine;
use recam_core::params::{edit, effective};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

const FIELDS: usize = 6;

fn main() {
    let text = include_str!("../../gmod/addon/data_static/recamcorder/params.json");
    let groups: Vec<serde_json::Value> = serde_json::from_str(text).unwrap();
    // Most groups only work when their part of the path is switched on.
    let mut cases = Vec::new();
    for c in groups.iter().flat_map(|g| g["c"].as_array().unwrap()) {
        let path = c["p"].as_str().unwrap();
        let values: Vec<String> = match c["k"].as_str().unwrap() {
            "range" => vec![c["min"].to_string(), c["max"].to_string()],
            "bool" => vec!["true".into(), "false".into()],
            "select" => c["o"].as_array().unwrap().iter().map(|o| o["v"].to_string()).collect(),
            _ => continue,
        };
        for value in values {
            let group = path.split('.').next().unwrap();
            let on = format!("{group}.enabled");
            let mut text = edit("", &on, Some("true")).unwrap_or_default();
            text = edit(&text, path, Some(&value)).unwrap();
            let knobs = match group {
                "dv" => r#"{"format_index":6}"#,
                "betacam" => r#"{"format_index":8}"#,
                _ => "{}",
            };
            cases.push((path.to_string(), format!("{path} = {value}"), knobs, text));
        }
    }
    std::panic::set_hook(Box::new(|info| eprintln!("PANIC {}", info.to_string().replace('\n', " "))));
    let started = Instant::now();
    let results: Vec<_> = cases
        .par_iter()
        .map(|(path, name, knobs, text)| {
            let run = catch_unwind(AssertUnwindSafe(|| {
                let mut machine = Machine::new(effective(knobs, text).unwrap());
                let mut input = RgbFrame::new(754, 480);
                let mut hash = std::hash::DefaultHasher::new();
                let mut size = (0, 0);
                let t = Instant::now();
                for n in 0..FIELDS {
                    for (i, v) in input.data.iter_mut().enumerate() {
                        let (x, y) = (i / 3 % 754 + n * 9, i / 3 / 754);
                        *v = ((x * 255 / 760) as u8) ^ ((y / 16 * 37 * (i % 3 + 1)) as u8);
                    }
                    let out = machine.process_field(&input);
                    assert_eq!(out.data.len(), out.width * out.height * 4);
                    out.data.hash(&mut hash);
                    size = (out.width, out.height);
                }
                (size, t.elapsed().as_secs_f64() / FIELDS as f64, hash.finish())
            }));
            (path, name, run.ok())
        })
        .collect();
    let mut odd = 0;
    for (_, name, result) in &results {
        match result {
            None => println!("FAILED  {name}"),
            Some((size, ..)) if *size != (754, 480) => odd += 1,
            _ => {}
        }
    }
    let mut slow: Vec<_> = results.iter().filter_map(|(_, n, r)| r.map(|r| (r.1, n))).collect();
    slow.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("{} cases in {:.0} s, {odd} with another picture size", results.len(), started.elapsed().as_secs_f64());
    // Many run at once here, so only the order means something.
    println!("slowest: {}", slow.iter().take(12).map(|s| format!("{} ({:.0} ms)", s.1, s.0 * 1e3)).collect::<Vec<_>>().join(", "));
    let mut pictures: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    for (path, _, result) in &results {
        pictures.entry(path).or_default().extend(result.map(|r| r.2));
    }
    let same: Vec<_> = pictures.iter().filter(|(_, h)| h.iter().all(|x| *x == h[0])).map(|(p, _)| *p).collect();
    println!("no difference: {}", same.join(" "));

    // One at a time, with the threads the game leaves to RARVS.
    let pool = rayon::ThreadPoolBuilder::new().num_threads(6).build().unwrap();
    for name in ["tape", "ld", "ced", "dvd", "vcd"] {
        let text = if name == "tape" { String::new() } else { edit("", &format!("{name}.enabled"), Some("true")).unwrap() };
        let mut machine = Machine::new(effective("{}", &text).unwrap());
        let mut input = RgbFrame::new(754, 480);
        let mut ms: Vec<f64> = (0..60)
            .map(|n| {
                input.data.iter_mut().enumerate().for_each(|(i, v)| *v = ((i / 3 % 754 + n * 9) * 255 / 1300) as u8);
                let t = Instant::now();
                pool.install(|| machine.process_field(&input).width);
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        let mean = ms.iter().sum::<f64>() / 60.0;
        ms.sort_by(f64::total_cmp);
        println!("{name:5} mean {mean:.1} ms per field, worst {:.1} ms", ms[59]);
    }
}
