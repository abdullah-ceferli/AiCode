//! Fast paths for compact numeric reductions. The original VM operations
//! remain available for other shapes and for a nearly exhausted step budget.
use crate::Result;
use crate::data::{Collection, Ty, finite, float};
use crate::engine::{Binary, Budget, Registers, Slot, runtime};
use crate::vm::Op;

fn overflow(pc: usize) -> crate::Error {
    runtime(pc, "overflow", "Result exceeds signed 64-bit arithmetic.")
}

// Compact zip checks equal lengths before the range. Retain that assertion,
// and only bypass the two indexing instructions when both are in bounds.
pub(crate) fn dot(
    ops: &[Op],
    pc: usize,
    index: Slot,
    limit: i64,
    s: &mut Registers,
    budget: &mut Budget,
) -> Result<bool> {
    let [
        Op::Get(x, a, i, None),
        Op::Get(y, b, j, None),
        Op::Binary(Binary::Mul, tmp, left, right),
        Op::Binary(Binary::Add, dst, acc, product),
        Op::Next(_),
    ] = *ops
    else {
        return Ok(false);
    };
    if i.id != index.id
        || j.id != index.id
        || x.id != left
        || y.id != right
        || tmp != product
        || dst != acc
    {
        return Ok(false);
    }
    let (Collection::Numbers(Ty::Ints, xs), Collection::Numbers(Ty::Ints, ys)) =
        (&s.lists[a], &s.lists[b])
    else {
        return Ok(false);
    };
    if limit != xs.len() as i64 || xs.len() != ys.len() || xs.len() > budget.steps / ops.len() {
        return Ok(false);
    }
    let mut value = s.r[dst];
    for (&x, &y) in xs.iter().zip(ys) {
        let p = x.checked_mul(y).ok_or_else(|| overflow(pc + 2))?;
        value = value.checked_add(p).ok_or_else(|| overflow(pc + 3))?;
    }
    s.r[dst] = value;
    budget.steps -= xs.len() * ops.len();
    Ok(true)
}

pub(crate) fn run(
    ops: &[Op],
    pc: usize,
    item: Slot,
    list: &Collection,
    r: &mut [i64],
    budget: &mut Budget,
) -> Result<bool> {
    let Collection::Numbers(ty, xs) = list else {
        return Ok(false);
    };
    // Running out of steps mid-loop must still report the exact instruction
    // (and the right error if arithmetic fails before then).
    if xs.is_empty() || xs.len().saturating_mul(ops.len()) > budget.steps {
        return Ok(false);
    }
    use Binary::*;
    use Op::{Binary as Bin, Float, If, Next, Nop};
    match *ops {
        [Bin(op @ (Add | Mul), dst, left, right), Next(_)]
            if dst == left && right == item.id && *ty == Ty::Ints =>
        {
            let mut acc = r[dst];
            for &n in xs {
                acc = if matches!(op, Add) {
                    acc.checked_add(n)
                } else {
                    acc.checked_mul(n)
                }
                .ok_or_else(|| overflow(pc))?;
            }
            r[dst] = acc;
            budget.steps -= 2 * xs.len();
        }
        [Float(op @ (Add | Mul), dst, left, right), Next(_)]
            if dst == left.id && right.id == item.id && *ty == Ty::Floats =>
        {
            let mut acc = float(r[dst]);
            for &n in xs {
                acc = if matches!(op, Add) {
                    acc + float(n)
                } else {
                    acc * float(n)
                };
                finite(acc, pc)?;
            }
            r[dst] = crate::data::bits(acc);
            budget.steps -= 2 * xs.len();
        }
        [Bin(Mul, temp, a, b), Bin(Add, dst, left, right), Next(_)]
            if *ty == Ty::Ints && a == item.id && a == b && right == temp && dst == left =>
        {
            let mut acc = r[dst];
            for &n in xs {
                let square = n.checked_mul(n).ok_or_else(|| overflow(pc))?;
                acc = acc.checked_add(square).ok_or_else(|| overflow(pc + 1))?;
            }
            r[dst] = acc;
            budget.steps -= 3 * xs.len();
        }
        // A skipped branch executes compare, if, next. A taken branch also
        // executes the optional square, the addition and the end of the if.
        [
            Bin(test @ (Gt | Ge | Lt | Le | Eq | Ne), cond, x, y),
            If(flag, target),
            ref middle @ ..,
            Nop,
            Next(_),
        ] if *ty == Ty::Ints
            && flag == cond
            && x == item.id
            && y != x
            && target == pc + ops.len() - 1 =>
        {
            let (dst, squared) = match *middle {
                [Bin(Add, d, l, v)] if d == l && v == item.id => (d, false),
                [Bin(Mul, t, a, b), Bin(Add, d, l, v)]
                    if a == item.id && b == a && d == l && v == t =>
                {
                    (d, true)
                }
                _ => return Ok(false),
            };
            let threshold = r[y];
            let mut acc = r[dst];
            let mut kept = 0;
            for &n in xs {
                let keep = match test {
                    Gt => n > threshold,
                    Ge => n >= threshold,
                    Lt => n < threshold,
                    Le => n <= threshold,
                    Eq => n == threshold,
                    Ne => n != threshold,
                    _ => unreachable!("comparison only"),
                };
                if keep {
                    kept += 1;
                    let v = if squared {
                        n.checked_mul(n).ok_or_else(|| overflow(pc + 2))?
                    } else {
                        n
                    };
                    acc = acc
                        .checked_add(v)
                        .ok_or_else(|| overflow(pc + ops.len() - 3))?;
                }
            }
            r[dst] = acc;
            budget.steps -= 3 * xs.len() + (ops.len() - 3) * kept;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
