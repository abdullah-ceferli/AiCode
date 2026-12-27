// Compact Rust equivalents for valid inputs within the integer range.
pub fn positive(xs:&[i64])->i64{xs.iter().filter(|&&x|x>0).sum()}
pub fn squares(xs:&[i64],low:i64)->i64{xs.iter().filter(|&&x|x>=low).map(|x|x*x).sum()}
pub fn clamp(xs:&[i64],low:i64,high:i64)->Vec<i64>{assert!(low<=high);xs.iter().map(|&x|x.clamp(low,high)).collect()}
pub fn factorial(n:i64)->i64{assert!(n>=0);(1..=n).product()}
pub fn dot(a:&[i64],b:&[i64])->i64{assert_eq!(a.len(),b.len());a.iter().zip(b).map(|(x,y)|x*y).sum()}
