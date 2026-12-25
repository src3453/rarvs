//! Helper of `recamcorder/gmod/check-active.py`: checks that the parameters
//! the add-on shows in grey really make no difference to the picture.
//!
//!   active values '<overrides>' '<knobs>'          the values in effect
//!   active effect '<overrides>' '<knobs>' a,b,c    those of a,b,c that change the picture

use rarvs_core::video::RgbFrame;
use recam_core::machine::Machine;
use recam_core::params::{edit, effective, flat};
use rayon::prelude::*;
use std::hash::{DefaultHasher, Hash, Hasher};

fn picture(knobs: &str, text: &str) -> u64 {
    let mut machine = Machine::new(effective(knobs, text).unwrap());
    let mut input = RgbFrame::new(754, 480);
    let mut hash = DefaultHasher::new();
    for n in 0..6 {
        for (i, v) in input.data.iter_mut().enumerate() {
            let (x, y) = (i / 3 % 754 + n * 9, i / 3 / 754);
            *v = ((x * 255 / 760) as u8) ^ ((y / 16 * 37 * (i % 3 + 1)) as u8);
        }
        machine.process_field(&input).data.hash(&mut hash);
    }
    hash.finish()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (base, knobs) = (&args[2], &args[3]);
    if args[1] == "values" {
        println!("{}", flat(&effective(knobs, base).unwrap()).unwrap());
        return;
    }
    let list = include_str!("../../gmod/addon/data_static/recamcorder/params.json");
    let groups: Vec<serde_json::Value> = serde_json::from_str(list).unwrap();
    let wanted: Vec<&str> = args[4].split(',').collect();
    let mut cases = Vec::new();
    for c in groups.iter().flat_map(|g| g["c"].as_array().unwrap()) {
        let path = c["p"].as_str().unwrap();
        if !wanted.contains(&path) || !c["cv"].is_null() {
            continue;
        }
        let values: Vec<String> = match c["k"].as_str().unwrap() {
            "range" => vec![c["min"].to_string(), c["max"].to_string()],
            "bool" => vec!["true".into(), "false".into()],
            "select" => c["o"].as_array().unwrap().iter().map(|o| o["v"].to_string()).collect(),
            _ => continue,
        };
        cases.extend(values.into_iter().enumerate().map(|(n, v)| (path, edit(base, path, Some(&v)).unwrap(), v, n)));
    }
    let same = picture(knobs, base);
    assert_eq!(same, picture(knobs, base), "the picture must be repeatable");
    // All at once first, each at its n-th value; one by one only if that shows.
    let most = cases.iter().map(|c| c.3).max().unwrap_or(0);
    let together = (0..=most).into_par_iter().all(|n| {
        let text = cases.iter().filter(|c| c.3 == n).fold(base.clone(), |t, c| edit(&t, c.0, Some(&c.2)).unwrap());
        picture(knobs, &text) == same
    });
    if together {
        println!("{} cases, effect: none", cases.len());
        return;
    }
    let changed: Vec<String> = cases
        .par_iter()
        .filter(|(_, text, ..)| picture(knobs, text) != same)
        .map(|(path, _, value, _)| format!("{path}={value}"))
        .collect();
    println!("{} cases, effect: {}", cases.len(), if changed.is_empty() { "only together".into() } else { changed.join(" ") });
}
