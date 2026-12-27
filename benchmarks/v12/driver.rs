//! Generated native AICode executable. Accept one JSON argument or JSON lines on stdin.
#![forbid(unsafe_code)]
#![allow(
    dead_code,
    unused_mut,
    unused_variables,
    unused_imports,
    unreachable_code
)]
mod common;
mod data;
mod database;
mod document;
mod engine;
mod files;
mod generated;
mod json_input;
mod network;

use common::*;
use serde_json::{Value, json};

#[path="../../squares/src/generated.rs"] mod squares;
#[path="../../dot/src/generated.rs"] mod dot;
use std::{hint::black_box,time::{Instant,Duration}};

// Handwritten Rust starts with the same borrowed, pre-parsed JSON as AICode.
// It validates names, sizes and signed numbers while streaming the calculation.
fn rust(task:usize, input:&Value)->Value {
    let obj=input.as_object().unwrap();
    assert_eq!(obj.len(), if task==0 {1} else {2});
    let xs=obj[if task==2 {"a"} else {"xs"}].as_array().unwrap();
    let mut acc=0i64;
    match task {
        0 => {
            assert!(xs.len()<=MAX_ITEMS);
            for x in xs {
                let n=x.as_i64().unwrap();
                if n>0 {acc=acc.checked_add(n).unwrap();}
            }
        }
        1 => {
            assert!(xs.len()<=MAX_ITEMS);
            let low=obj["low"].as_i64().unwrap();
            for x in xs {
                let n=x.as_i64().unwrap();
                if n>=low {acc=acc.checked_add(n.checked_mul(n).unwrap()).unwrap();}
            }
        }
        _ => {
            let ys=obj["b"].as_array().unwrap();
            assert_eq!(xs.len(),ys.len());
            assert!(xs.len()+ys.len()<=MAX_ITEMS);
            for (x,y) in xs.iter().zip(ys) {
                let product=x.as_i64().unwrap().checked_mul(y.as_i64().unwrap()).unwrap();
                acc=acc.checked_add(product).unwrap();
            }
        }
    }
    Value::from(acc)
}

fn sample(f:&dyn Fn(&Value)->Value,x:&Value)->f64{
    let start=Instant::now();
    let mut count=0;
    while start.elapsed()<Duration::from_millis(100) {
        for _ in 0..16 { black_box(f(black_box(x))); }
        count+=16;
    }
    start.elapsed().as_secs_f64()*1e6/count as f64
}

fn main(){
    let xs: Vec<i64>=(0..10000).map(|i|(i*37)%101-50).collect();
    let ys: Vec<i64>=(0..10000).map(|i|(i*79)%107-53).collect();
    let natives:[fn(&Value)->Result<Value>;3]=[generated::run,squares::run,dot::run];
    let mut table=vec![];
    for (task,(name,code,input)) in [
        ("positive sum",include_str!("../../../../examples/positive.ai"),json!({"xs":xs})),
        ("filtered squares", include_str!("../../../../examples/squares.ai"),json!({"xs":xs,"low":-10})),
        ("dot product",include_str!("../../../../examples/dot.ai"),json!({"a":xs,"b":ys})),
    ].into_iter().enumerate(){
        let p=aicode::Program::compile(code).unwrap();
        let native=natives[task];
        let funcs:[&dyn Fn(&Value)->Value;3]=[&|v|rust(task,v),&|v|native(v).unwrap(),&|v|p.run(v).unwrap()];
        let want=rust(task,&input);
        for f in funcs { for _ in 0..10{assert_eq!(f(black_box(&input)),want);} }
        let mut samples=[vec![],vec![],vec![]];
        for round in 0..9 {
            for n in 0..3 {
                let i=(n+round)%3;
                samples[i].push(sample(funcs[i],&input));
            }
        }
        let medians=samples.clone().map(|mut times|{times.sort_by(f64::total_cmp);times[4]});
        eprintln!("{name} in us: {medians:?}");
        table.push(json!({"task":name,"answer":want,"median_us":medians,"samples_us":samples}));
    }
    println!("{}",serde_json::to_string_pretty(&json!({"columns":["handwritten Rust","AICode native","AICode VM"],"list_length":10000,"results":table})).unwrap());
}
