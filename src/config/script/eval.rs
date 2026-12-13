use super::parse::{parse, BinOp, Expr};
use super::{EvalContext, EvalError, EvalValue, Variables};

struct Interp<'a> {
    source: &'a str,
    vars: &'a mut Variables,
    ctx: &'a dyn EvalContext,
}

impl<'a> Interp<'a> {
    fn err(&self, message: impl Into<String>) -> EvalError {
        EvalError {
            expr: self.source.to_string(),
            message: message.into(),
        }
    }

    fn type_err(&self, what: &str, expected: &str, got: EvalValue) -> EvalError {
        let got_name = match got {
            EvalValue::Number(_) => "number",
            EvalValue::Bool(_) => "boolean",
        };
        self.err(format!("{what} requires {expected} but got {got_name}"))
    }

    fn eval(&mut self, expr: &Expr) -> Result<EvalValue, EvalError> {
        match expr {
            Expr::Num(n) => Ok(EvalValue::Number(*n)),
            Expr::Bool(b) => Ok(EvalValue::Bool(*b)),
            Expr::Path(path) => self.eval_path(path),
            Expr::Method { target, name, args } => self.eval_method(target, name, args),
            Expr::Not(inner) => match self.eval(inner)? {
                EvalValue::Bool(b) => Ok(EvalValue::Bool(!b)),
                got => Err(self.type_err("logical not `!`", "boolean", got)),
            },
            Expr::Neg(inner) => match self.eval(inner)? {
                EvalValue::Number(n) => Ok(EvalValue::Number(-n)),
                got => Err(self.type_err("unary `-`", "number", got)),
            },
            Expr::Bin { op, lhs, rhs } => self.eval_bin(*op, lhs, rhs),
            Expr::And(lhs, rhs) => {
                if !self.eval_bool(lhs, "left operand of `&&`")? {
                    Ok(EvalValue::Bool(false))
                } else {
                    Ok(EvalValue::Bool(
                        self.eval_bool(rhs, "right operand of `&&`")?,
                    ))
                }
            }
            Expr::Or(lhs, rhs) => {
                if self.eval_bool(lhs, "left operand of `||`")? {
                    Ok(EvalValue::Bool(true))
                } else {
                    Ok(EvalValue::Bool(
                        self.eval_bool(rhs, "right operand of `||`")?,
                    ))
                }
            }
            Expr::Ternary { cond, then, else_ } => {
                if self.eval_bool(cond, "ternary condition")? {
                    self.eval(then)
                } else {
                    self.eval(else_)
                }
            }
        }
    }

    fn eval_bool(&mut self, expr: &Expr, what: &str) -> Result<bool, EvalError> {
        match self.eval(expr)? {
            EvalValue::Bool(b) => Ok(b),
            got => Err(self.type_err(what, "boolean", got)),
        }
    }

    fn eval_num(&mut self, expr: &Expr, what: &str) -> Result<f64, EvalError> {
        match self.eval(expr)? {
            EvalValue::Number(n) => Ok(n),
            got => Err(self.type_err(what, "number", got)),
        }
    }

    fn eval_bin(&mut self, op: BinOp, lhs: &Expr, rhs: &Expr) -> Result<EvalValue, EvalError> {
        use BinOp::{Add, Div, Eq, Ge, Gt, Le, Lt, Mul, Ne, Sub};
        match op {
            Add | Sub | Mul | Div => {
                let a = self.eval_num(lhs, "left operand of arithmetic")?;
                let b = self.eval_num(rhs, "right operand of arithmetic")?;
                let n = match op {
                    Add => a + b,
                    Sub => a - b,
                    Mul => a * b,
                    Div => a / b,
                    _ => unreachable!(),
                };
                Ok(EvalValue::Number(n))
            }
            Lt | Le | Gt | Ge => {
                let a = self.eval_num(lhs, "left operand of comparison")?;
                let b = self.eval_num(rhs, "right operand of comparison")?;
                let r = match op {
                    Lt => a < b,
                    Le => a <= b,
                    Gt => a > b,
                    Ge => a >= b,
                    _ => unreachable!(),
                };
                Ok(EvalValue::Bool(r))
            }
            Eq | Ne => {
                let a = self.eval(lhs)?;
                let b = self.eval(rhs)?;
                let r = match (a, b) {
                    (EvalValue::Number(x), EvalValue::Number(y)) => x == y,
                    (EvalValue::Bool(x), EvalValue::Bool(y)) => x == y,
                    _ => {
                        return Err(self.type_err(
                            "equality comparison",
                            "values of the same type",
                            b,
                        ))
                    }
                };
                Ok(EvalValue::Bool(if op == Eq { r } else { !r }))
            }
        }
    }

    /// 識別子パスの解決。優先順位は Math（括弧抜け参照）/ mascot.* / 注入変数 / 属性。
    fn eval_path(&mut self, path: &str) -> Result<EvalValue, EvalError> {
        if path.starts_with("Math.") {
            // 括弧の無い `Math.random` 等は JS では関数オブジェクト参照となり、
            // 数値演算では NaN になる。資産の括弧抜け式 2 件
            // （`Math.random*100` → Java (int)NaN = 0）がこの挙動に依存するため
            // エラーにせず NaN を返す。
            return Ok(EvalValue::Number(f64::NAN));
        }
        if path.starts_with("mascot.") {
            if let Some(n) = self.ctx.number(path) {
                return Ok(EvalValue::Number(n));
            }
            if let Some(b) = self.ctx.boolean(path) {
                return Ok(EvalValue::Bool(b));
            }
            return Err(self.err(format!("unknown mascot variable: {path}")));
        }
        if let Some(n) = self.vars.injected.get(path) {
            return Ok(EvalValue::Number(*n));
        }
        // 属性（ActionReference 由来）は Script の再帰評価・キャッシュ意味論を
        // そのまま踏襲する（同名は injected が優先・上で解決済み）。
        if let Some(var) = self.vars.attrs.get(path).cloned() {
            let ctx = self.ctx;
            return self.vars.eval_quiet(&var, ctx);
        }
        Err(self.err(format!("unknown identifier: {path}")))
    }

    /// メソッド呼び出し。対応範囲は Math.random/abs/min と isOn のみ（資産で使用の全種）。
    fn eval_method(
        &mut self,
        target: &str,
        name: &str,
        args: &[Expr],
    ) -> Result<EvalValue, EvalError> {
        if target == "Math" {
            return match (name, args.len()) {
                ("random", 0) => Ok(EvalValue::Number(self.ctx.random_unit())),
                ("abs", 1) => Ok(EvalValue::Number(
                    self.eval_num(&args[0], "argument of Math.abs")?.abs(),
                )),
                ("min", 2) => {
                    let a = self.eval_num(&args[0], "first argument of Math.min")?;
                    let b = self.eval_num(&args[1], "second argument of Math.min")?;
                    Ok(EvalValue::Number(java_min(a, b)))
                }
                _ => Err(self.err(format!(
                    "unsupported Math function: Math.{} ({} arguments)",
                    name,
                    args.len()
                ))),
            };
        }
        if target.is_empty() {
            return Err(self.err(format!("method call has no target: {name}")));
        }
        if name == "isOn" && args.len() == 1 {
            let (x, y) = self.eval_point(&args[0])?;
            return Ok(EvalValue::Bool(self.ctx.is_on(target, x, y)));
        }
        Err(self.err(format!("unsupported method call: {target}.{name}")))
    }

    /// isOn の引数点。`mascot.anchor` はアンカー点 (anchor.x, anchor.y) に展開する
    /// （資産 21 式すべてがこの形式）。それ以外は評価値を x / y 両方に使う。
    fn eval_point(&mut self, arg: &Expr) -> Result<(f64, f64), EvalError> {
        if let Expr::Path(path) = arg {
            if path == "mascot.anchor" {
                let x = self
                    .ctx
                    .number("mascot.anchor.x")
                    .ok_or_else(|| self.err("unknown mascot variable: mascot.anchor.x"))?;
                let y = self
                    .ctx
                    .number("mascot.anchor.y")
                    .ok_or_else(|| self.err("unknown mascot variable: mascot.anchor.y"))?;
                return Ok((x, y));
            }
        }
        let n = self.eval_num(arg, "argument of isOn")?;
        Ok((n, n))
    }
}

/// Java `Math.min(double, double)` 相当。どちらかが NaN なら NaN。
fn java_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// 式 1 本を評価する（パース → AST 評価）。
pub(super) fn evaluate(
    vars: &mut Variables,
    source: &str,
    ctx: &dyn EvalContext,
) -> Result<EvalValue, EvalError> {
    let expr = parse(source)?;
    let mut interp = Interp { source, vars, ctx };
    interp.eval(&expr)
}
