use aicode::{Program, pack};
use serde_json::json;

mod reference {
    include!("../benchmarks/reference.rs");
}

fn load(source: &str) -> Program {
    Program::compile(&pack(source)).unwrap()
}

#[test]
fn packed_programs_match_rust() {
    let positive = load(include_str!("../examples/positive.ai"));
    let squares = load(include_str!("../examples/squares.ai"));
    let clamp = load(include_str!("../examples/clamp.ai"));
    let dot = load(include_str!("../examples/dot.ai"));
    let factorial = load(include_str!("../examples/factorial.ai"));
    for n in 0..=20 {
        assert_eq!(
            factorial.run(&json!({"n":n})).unwrap(),
            reference::factorial(n)
        );
    }
    for n in 0..=100 {
        let a: Vec<i64> = (0..n).map(|i| (13 * i + 7 * n) % 29 - 14).collect();
        let b: Vec<i64> = (0..n).map(|i| (i * i + n) % 17 - 8).collect();
        let low = n % 11 - 8;
        assert_eq!(
            positive.run(&json!({"xs":a})).unwrap(),
            reference::positive(&a)
        );
        assert_eq!(
            squares.run(&json!({"xs":a,"low":low})).unwrap(),
            reference::squares(&a, low)
        );
        assert_eq!(
            clamp.run(&json!({"xs":a,"low":low,"high":8})).unwrap(),
            json!(reference::clamp(&a, low, 8))
        );
        assert_eq!(
            dot.run(&json!({"a":a,"b":b})).unwrap(),
            reference::dot(&a, &b)
        );
    }
}

#[test]
fn json_and_compact_agree() {
    let json_program = Program::compile(include_str!("../examples/positive.json")).unwrap();
    let compact = load(include_str!("../examples/positive.ai"));
    for a in -4..=4 {
        for b in -4..=4 {
            let input = json!({"xs":[a,b,b-a]});
            assert_eq!(
                json_program.run(&input).unwrap(),
                compact.run(&input).unwrap()
            );
        }
    }
}
