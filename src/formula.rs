//! 매개변수 수식: 사칙연산, 거듭제곱, 비교, 조건·논리, 삼각·수학 함수와 단위 검사.
//! 길이는 mm, 면적은 mm², 체적은 mm³, 각도는 도(°)로 계산한다.

use crate::i18n::{tr, trf};

/// 값의 차원 (길이의 차수, 각도의 차수). 둘 다 0인 값은 어떤 단위와도 더할 수 있다.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Dim(pub i8, pub i8);

impl Dim {
    pub const NONE: Dim = Dim(0, 0);
    pub const ANGLE: Dim = Dim(0, 1);
    pub fn label(self) -> String {
        match self {
            Dim(0, 0) => tr("number", "숫자").into(),
            Dim(1, 0) => tr("length", "길이").into(),
            Dim(2, 0) => tr("area", "면적").into(),
            Dim(3, 0) => tr("volume", "체적").into(),
            Dim(0, 1) => tr("angle", "각도").into(),
            Dim(l, a) => format!("mm^{l} °^{a}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number(f64),
    Name(String, usize),
    Negate(Box<Expr>),
    Binary(&'static str, usize, Box<Expr>, Box<Expr>),
    Call(&'static str, usize, Vec<Expr>),
}

/// (이름, 인수 수. 0은 인수 없음, usize::MAX는 두 개 이상)
const FUNCTIONS: [(&str, usize); 23] = [
    ("sin", 1),
    ("cos", 1),
    ("tan", 1),
    ("asin", 1),
    ("acos", 1),
    ("atan", 1),
    ("atan2", 2),
    ("sqrt", 1),
    ("abs", 1),
    ("round", 1),
    ("roundup", 1),
    ("rounddown", 1),
    ("exp", 1),
    ("ln", 1),
    ("log", 1),
    ("min", usize::MAX),
    ("max", usize::MAX),
    ("if", 3),
    ("and", usize::MAX),
    ("or", usize::MAX),
    ("not", 1),
    ("rad", 1),
    ("deg", 1),
];

struct Parser {
    s: Vec<char>,
    i: usize,
    depth: usize,
}

/// 오류 위치를 붙인다 (1부터 센 글자 위치).
fn at(column: usize, message: impl Into<String>) -> String {
    format!("{} ({} {})", message.into(), tr("column", "위치"), column + 1)
}

impl Parser {
    fn peek(&mut self) -> Option<char> {
        while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
        self.s.get(self.i).copied()
    }

    fn operator(&mut self, list: &[&'static str]) -> Option<(&'static str, usize)> {
        self.peek()?;
        let start = self.i;
        let found = list.iter().find(|op| op.chars().enumerate().all(|(k, c)| self.s.get(start + k) == Some(&c)))?;
        self.i += found.len();
        Some((found, start))
    }

    fn comparison(&mut self) -> Result<Expr, String> {
        let mut v = self.sum()?;
        while let Some((op, col)) = self.operator(&["<=", ">=", "<>", "<", ">", "="]) {
            v = Expr::Binary(op, col, Box::new(v), Box::new(self.sum()?));
        }
        Ok(v)
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut v = self.term()?;
        while let Some((op, col)) = self.operator(&["+", "-"]) {
            v = Expr::Binary(op, col, Box::new(v), Box::new(self.term()?));
        }
        Ok(v)
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut v = self.unary()?;
        while let Some((op, col)) = self.operator(&["*", "/"]) {
            v = Expr::Binary(op, col, Box::new(v), Box::new(self.unary()?));
        }
        Ok(v)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > 100 {
            return Err(tr("Formula is too complex", "수식이 너무 복잡합니다").into());
        }
        let out = if self.operator(&["-"]).is_some() {
            Expr::Negate(Box::new(self.unary()?))
        } else {
            let base = self.atom()?;
            match self.operator(&["^"]) {
                Some((op, col)) => Expr::Binary(op, col, Box::new(base), Box::new(self.unary()?)),
                None => base,
            }
        };
        self.depth -= 1;
        Ok(out)
    }

    fn close(&mut self) -> Result<(), String> {
        if self.peek() != Some(')') {
            return Err(at(self.i, tr("Unclosed parenthesis", "괄호가 닫히지 않았습니다")));
        }
        self.i += 1;
        Ok(())
    }

    fn atom(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Some('(') => {
                self.i += 1;
                let v = self.comparison()?;
                self.close()?;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                    self.i += 1;
                }
                let text: String = self.s[start..self.i].iter().collect();
                text.parse().map(Expr::Number).map_err(|_| at(start, tr("Invalid number", "숫자 형식 오류")))
            }
            Some(c) if c.is_alphabetic() || c == '_' => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                    self.i += 1;
                }
                let name: String = self.s[start..self.i].iter().collect();
                if self.peek() != Some('(') {
                    return Ok(Expr::Name(name, start));
                }
                self.i += 1;
                if name.eq_ignore_ascii_case("pi") {
                    self.close()?;
                    return Ok(Expr::Number(std::f64::consts::PI));
                }
                let Some(&(function, count)) = FUNCTIONS.iter().find(|f| f.0.eq_ignore_ascii_case(&name)) else {
                    return Err(at(start, trf!("Unknown function '{name}'", "알 수 없는 함수 '{name}'")));
                };
                let mut args = vec![self.comparison()?];
                while self.operator(&[","]).is_some() {
                    args.push(self.comparison()?);
                }
                self.close()?;
                if (count == usize::MAX && args.len() < 2) || (count != usize::MAX && args.len() != count) {
                    return Err(at(start, trf!("Wrong number of arguments for {function}", "{function} 함수의 인수 개수 오류")));
                }
                Ok(Expr::Call(function, start, args))
            }
            _ => Err(at(self.i, tr("Formula error", "수식 오류"))),
        }
    }
}

pub fn parse(text: &str) -> Result<Expr, String> {
    if text.len() > 400 {
        return Err(tr("Formula is too long", "수식이 너무 깁니다").into());
    }
    let mut p = Parser { s: text.chars().collect(), i: 0, depth: 0 };
    let v = p.comparison()?;
    if p.peek().is_some() {
        return Err(at(p.i, tr("Formula error", "수식 오류")));
    }
    Ok(v)
}

type Lookup<'a> = dyn FnMut(&str) -> Result<f64, String> + 'a;

fn truth(v: bool) -> f64 {
    if v { 1.0 } else { 0.0 }
}

pub fn eval(e: &Expr, lookup: &mut Lookup) -> Result<f64, String> {
    let v = match e {
        Expr::Number(v) => *v,
        Expr::Name(n, _) => lookup(n)?,
        Expr::Negate(a) => -eval(a, lookup)?,
        Expr::Binary(op, col, a, b) => {
            let (a, b) = (eval(a, lookup)?, eval(b, lookup)?);
            let near = (a - b).abs() < 1e-9;
            match *op {
                "+" => a + b,
                "-" => a - b,
                "*" => a * b,
                "/" if b == 0.0 => return Err(at(*col, tr("Division by zero", "0으로 나눌 수 없습니다"))),
                "/" => a / b,
                "^" => a.powf(b),
                "=" => truth(near),
                "<>" => truth(!near),
                "<" => truth(a < b && !near),
                ">" => truth(a > b && !near),
                "<=" => truth(a < b || near),
                _ => truth(a > b || near),
            }
        }
        // 조건은 선택한 쪽만 계산한다.
        Expr::Call("if", _, args) => {
            let pick = if eval(&args[0], lookup)? != 0.0 { 1 } else { 2 };
            eval(&args[pick], lookup)?
        }
        Expr::Call(name, col, args) => {
            let mut v = Vec::with_capacity(args.len());
            for a in args {
                v.push(eval(a, lookup)?);
            }
            let x = v[0];
            match *name {
                "sin" => x.to_radians().sin(),
                "cos" => x.to_radians().cos(),
                "tan" => x.to_radians().tan(),
                "asin" => x.asin().to_degrees(),
                "acos" => x.acos().to_degrees(),
                "atan" => x.atan().to_degrees(),
                "atan2" => x.atan2(v[1]).to_degrees(),
                "sqrt" => x.sqrt(),
                "abs" => x.abs(),
                "round" => x.round(),
                "roundup" => x.ceil(),
                "rounddown" => x.floor(),
                "exp" => x.exp(),
                "ln" => x.ln(),
                "log" => x.log10(),
                "min" => v.iter().copied().fold(x, f64::min),
                "max" => v.iter().copied().fold(x, f64::max),
                "and" => truth(v.iter().all(|x| *x != 0.0)),
                "or" => truth(v.iter().any(|x| *x != 0.0)),
                "not" => truth(x == 0.0),
                "rad" => x.to_radians(),
                "deg" => x.to_degrees(),
                _ => return Err(at(*col, tr("Formula error", "수식 오류"))),
            }
        }
    };
    if !v.is_finite() {
        return Err(tr("Value out of range", "값의 범위를 벗어났습니다").into());
    }
    Ok(v)
}

fn same(col: usize, a: Dim, b: Dim) -> Result<Dim, String> {
    if a == Dim::NONE || a == b {
        Ok(b)
    } else if b == Dim::NONE {
        Ok(a)
    } else {
        Err(at(col, trf!("Units do not match: {} and {}", "단위가 맞지 않습니다: {}, {}", a.label(), b.label())))
    }
}

/// 수식 결과의 차원. 맞지 않는 단위 연산은 위치와 함께 거부한다.
pub fn dim(e: &Expr, lookup: &mut dyn FnMut(&str) -> Result<Dim, String>) -> Result<Dim, String> {
    Ok(match e {
        Expr::Number(_) => Dim::NONE,
        Expr::Name(n, _) => lookup(n)?,
        Expr::Negate(a) => dim(a, lookup)?,
        Expr::Binary(op, col, a, b) => {
            let exponent = if let Expr::Number(v) = **b { Some(v) } else { None };
            let (a, b) = (dim(a, lookup)?, dim(b, lookup)?);
            let too_high = || at(*col, tr("Units are too complex", "단위의 차수가 너무 큽니다"));
            match *op {
                "+" | "-" => same(*col, a, b)?,
                "*" => Dim(a.0.checked_add(b.0).ok_or_else(too_high)?, a.1.checked_add(b.1).ok_or_else(too_high)?),
                "/" => Dim(a.0.checked_sub(b.0).ok_or_else(too_high)?, a.1.checked_sub(b.1).ok_or_else(too_high)?),
                "^" => match exponent {
                    _ if b != Dim::NONE => return Err(at(*col, tr("An exponent cannot have a unit", "지수에는 단위를 쓸 수 없습니다"))),
                    _ if a == Dim::NONE => Dim::NONE,
                    Some(n) if n.fract() == 0.0 && n.abs() <= 3.0 => Dim(a.0 * n as i8, a.1 * n as i8),
                    _ => {
                        return Err(at(
                            *col,
                            tr("A value with a unit needs a whole number exponent", "단위가 있는 값의 지수는 정수여야 합니다"),
                        ));
                    }
                },
                _ => {
                    same(*col, a, b)?;
                    Dim::NONE
                }
            }
        }
        Expr::Call(name, col, args) => {
            let mut d = Vec::with_capacity(args.len());
            for a in args {
                d.push(dim(a, lookup)?);
            }
            let need = |ok: bool| {
                if ok {
                    Ok(())
                } else {
                    Err(at(*col, trf!("{name} cannot take this unit", "{name} 함수에 쓸 수 없는 단위입니다")))
                }
            };
            match *name {
                "sin" | "cos" | "tan" | "rad" => {
                    need(d[0] == Dim::NONE || d[0] == Dim::ANGLE)?;
                    Dim::NONE
                }
                "asin" | "acos" | "atan" | "deg" => {
                    need(d[0] == Dim::NONE)?;
                    Dim::ANGLE
                }
                "atan2" => {
                    same(*col, d[0], d[1])?;
                    Dim::ANGLE
                }
                "sqrt" => {
                    need(d[0].0 % 2 == 0 && d[0].1 % 2 == 0)?;
                    Dim(d[0].0 / 2, d[0].1 / 2)
                }
                "exp" | "ln" | "log" => {
                    need(d[0] == Dim::NONE)?;
                    Dim::NONE
                }
                "min" | "max" => d.iter().try_fold(Dim::NONE, |a, b| same(*col, a, *b))?,
                "if" => same(*col, d[1], d[2])?,
                "and" | "or" | "not" => Dim::NONE,
                _ => d[0],
            }
        }
    })
}

pub fn evaluate(text: &str, lookup: &mut Lookup) -> Result<f64, String> {
    let v = eval(&parse(text)?, lookup)?;
    if v.abs() > 1e16 {
        return Err(tr("Value out of range", "값의 범위를 벗어났습니다").into());
    }
    Ok(v)
}

/// 수식 안의 매개변수 이름을 바꾼다.
pub fn rename(text: &str, old: &str, new: &str) -> String {
    fn collect(e: &Expr, old: &str, out: &mut Vec<usize>) {
        match e {
            Expr::Number(_) => {}
            Expr::Name(n, col) => {
                if n == old {
                    out.push(*col);
                }
            }
            Expr::Negate(a) => collect(a, old, out),
            Expr::Binary(_, _, a, b) => {
                collect(a, old, out);
                collect(b, old, out);
            }
            Expr::Call(_, _, args) => args.iter().for_each(|a| collect(a, old, out)),
        }
    }
    let Ok(e) = parse(text) else { return text.to_string() };
    let mut columns = Vec::new();
    collect(&e, old, &mut columns);
    columns.sort_unstable();
    let mut chars: Vec<char> = text.chars().collect();
    for col in columns.into_iter().rev() {
        chars.splice(col..col + old.chars().count(), new.chars());
    }
    chars.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Result<f64, String> {
        evaluate(text, &mut |n| match n {
            "W" => Ok(1000.0),
            "A" => Ok(30.0),
            _ => Err(format!("no {n}")),
        })
    }

    fn unit(text: &str) -> Result<Dim, String> {
        dim(&parse(text).unwrap(), &mut |n| Ok(if n == "A" { Dim::ANGLE } else { Dim(1, 0) }))
    }

    #[test]
    fn functions_comparisons_and_conditions() {
        for (text, expected) in [
            ("W*sin(A)", 500.0),
            ("sqrt(W^2)", 1000.0),
            ("-2^2", -4.0),
            ("if(W > 500, W/2, 1/0)", 500.0),
            ("if(and(W = 1000, not(A < 10)), 1, 0)", 1.0),
            ("or(W < 1, W <> 1000)", 0.0),
            ("max(1, W, 3) + min(5, 2)", 1002.0),
            ("roundup(1.2) + rounddown(1.8) + round(2.5)", 6.0),
            ("atan(1)", 45.0),
            ("deg(pi())", 180.0),
        ] {
            assert!((value(text).unwrap() - expected).abs() < 1e-9, "{text}");
        }
        for text in ["1/0", "sqrt(-1)", "foo(1)", "if(1,2)", "(1", "1 +", "Q"] {
            assert!(value(text).is_err(), "{text}");
        }
        assert!(value("1 + foo(2)").unwrap_err().contains("5"));
    }

    #[test]
    fn units_are_checked() {
        assert_eq!(unit("W - 40").unwrap(), Dim(1, 0));
        assert_eq!(unit("W*W").unwrap(), Dim(2, 0));
        assert_eq!(unit("sqrt(W*W)").unwrap(), Dim(1, 0));
        assert_eq!(unit("W*cos(A)").unwrap(), Dim(1, 0));
        assert_eq!(unit("atan(W/W) + A").unwrap(), Dim::ANGLE);
        for text in ["W + W*W", "W + A", "sin(W)", "exp(W)", "2^W", "if(1, W, A)", "W > A"] {
            assert!(unit(text).is_err(), "{text}");
        }
        assert_eq!(rename("W + Wa*max(W, 2)", "W", "Width"), "Width + Wa*max(Width, 2)");
    }
}
