use super::EvalError;

/// AST の深さ上限。構築時に制限して、評価・Drop 時のスタックオーバーフローも防ぐ。
const MAX_EXPR_DEPTH: usize = 256;

/// 再帰下降パーサのネスト上限。1 段の括弧で優先順位チェーン約 9 段の
/// スタックフレームを消費するため、AST 深さ上限より低く設定して実スタックを守る。
/// 正当な資産式の括弧ネストは数段。
const MAX_PARSE_DEPTH: usize = 64;

#[derive(Debug, Clone)]
pub(super) enum Expr {
    Num(f64),
    Bool(bool),
    /// ドット区切りの識別子列（mascot.environment.workArea.left 等）。
    Path(String),
    /// `target.name(args)` 形式（Math.random() / mascot.environment.floor.isOn(mascot.anchor)）。
    Method {
        target: String,
        name: String,
        args: Vec<Expr>,
    },
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Bin {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        else_: Box<Expr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Sym(Sym),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sym {
    Plus,
    Minus,
    Star,
    Slash,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Not,
    Question,
    Colon,
    LParen,
    RParen,
    Dot,
    Comma,
}

/// 式ソースをトークン列へ分解する。空白（空白・改行・タブ・CR）はスキップする。
/// 資産には物理複数行にまたがる式が 14 件あるため改行をまたいで解析できる必要がある。
fn lex(source: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // 数値リテラル（整数部 + 任意の小数部）
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            if i < chars.len() && chars[i] == '.' {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = chars[start..i].iter().collect();
            let n = text
                .parse::<f64>()
                .map_err(|_| format!("not a valid number: {text}"))?;
            toks.push(Tok::Num(n));
            continue;
        }
        // 識別子（mascot / FootX / Math / _x / $x 等）
        if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            toks.push(Tok::Ident(chars[start..i].iter().collect()));
            continue;
        }
        // 2 文字記号
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        let two_sym = match two.as_str() {
            "==" => Some(Sym::Eq),
            "!=" => Some(Sym::Ne),
            "<=" => Some(Sym::Le),
            ">=" => Some(Sym::Ge),
            "&&" => Some(Sym::AndAnd),
            "||" => Some(Sym::OrOr),
            _ => None,
        };
        if let Some(sym) = two_sym {
            toks.push(Tok::Sym(sym));
            i += 2;
            continue;
        }
        // 1 文字記号
        let one_sym = match c {
            '+' => Some(Sym::Plus),
            '-' => Some(Sym::Minus),
            '*' => Some(Sym::Star),
            '/' => Some(Sym::Slash),
            '<' => Some(Sym::Lt),
            '>' => Some(Sym::Gt),
            '!' => Some(Sym::Not),
            '?' => Some(Sym::Question),
            ':' => Some(Sym::Colon),
            '(' => Some(Sym::LParen),
            ')' => Some(Sym::RParen),
            '.' => Some(Sym::Dot),
            ',' => Some(Sym::Comma),
            _ => None,
        };
        match one_sym {
            Some(sym) => {
                toks.push(Tok::Sym(sym));
                i += 1;
            }
            None => return Err(format!("unknown character: {c}")),
        }
    }
    Ok(toks)
}

/// パース途中の式と、その AST の深さ。深さはリーフ = 1、
/// 子を持つノードは max(子の深さ) + 1。構築のたびに上限を確認する。
struct Node {
    expr: Expr,
    depth: usize,
}

/// 再帰下降パーサ。演算子の優先度は次のとおり。
/// 単項（! -）> 乗除 > 加減 > 関係（< <= > >=）> 等価（== !=）> && > || > 三項（最低）。
/// 二項演算は左結合、三項は右結合。
struct Parser<'s> {
    toks: Vec<Tok>,
    pos: usize,
    source: &'s str,
    /// 再帰下降の現在深さ。括弧・単項・三項・引数の入れ子で増減する。
    recursion: usize,
}

impl<'s> Parser<'s> {
    fn err(&self, message: impl Into<String>) -> EvalError {
        EvalError {
            expr: self.source.to_string(),
            message: message.into(),
        }
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn bump(&mut self) -> Option<Tok> {
        let tok = self.toks.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn eat(&mut self, sym: Sym) -> bool {
        if matches!(self.peek(), Some(Tok::Sym(s)) if *s == sym) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, sym: Sym, what: &str) -> Result<(), EvalError> {
        if self.eat(sym) {
            Ok(())
        } else {
            Err(self.err(format!("{what} is required but not found")))
        }
    }

    fn too_deep(&self) -> EvalError {
        self.err(format!(
            "expression nesting too deep (limit {MAX_EXPR_DEPTH})"
        ))
    }

    fn recursion_too_deep(&self) -> EvalError {
        self.err(format!(
            "expression nesting too deep (parse limit {MAX_PARSE_DEPTH})"
        ))
    }

    /// AST 深さの上限チェック。超過は panic せず既存の EvalError 経路で返す。
    fn check_depth(&self, depth: usize) -> Result<(), EvalError> {
        if depth > MAX_EXPR_DEPTH {
            Err(self.too_deep())
        } else {
            Ok(())
        }
    }

    /// 左結合二項ノードを構築する。バンドル前後の深さを確認し、長大チェーンで
    /// 上限を超えたら Err（AST を深くしすぎない = 評価・Drop の再帰も有界）。
    fn binary(&self, op: BinOp, lhs: Node, rhs: Node) -> Result<Node, EvalError> {
        let depth = lhs.depth.max(rhs.depth) + 1;
        self.check_depth(depth)?;
        Ok(Node {
            expr: Expr::Bin {
                op,
                lhs: Box::new(lhs.expr),
                rhs: Box::new(rhs.expr),
            },
            depth,
        })
    }

    /// 式全体をパースし、全トークンを消費できていることを確認する。
    fn parse_expr(&mut self) -> Result<Node, EvalError> {
        let node = self.parse_ternary()?;
        if self.pos != self.toks.len() {
            return Err(self.err("unexpected token after expression"));
        }
        Ok(node)
    }

    /// 再帰下降の深さを数える。括弧・三項・引数はこの
    /// `parse_ternary`（および `parse_unary`）を通るため、ここで上限を確認する。
    fn parse_ternary(&mut self) -> Result<Node, EvalError> {
        if self.recursion >= MAX_PARSE_DEPTH {
            return Err(self.recursion_too_deep());
        }
        self.recursion += 1;
        let result = self.parse_ternary_inner();
        self.recursion -= 1;
        result
    }

    fn parse_ternary_inner(&mut self) -> Result<Node, EvalError> {
        let cond = self.parse_or()?;
        if self.eat(Sym::Question) {
            let then = self.parse_ternary()?;
            self.expect(Sym::Colon, "ternary `:`")?;
            let else_ = self.parse_ternary()?;
            let depth = cond.depth.max(then.depth).max(else_.depth) + 1;
            self.check_depth(depth)?;
            Ok(Node {
                expr: Expr::Ternary {
                    cond: Box::new(cond.expr),
                    then: Box::new(then.expr),
                    else_: Box::new(else_.expr),
                },
                depth,
            })
        } else {
            Ok(cond)
        }
    }

    fn parse_or(&mut self) -> Result<Node, EvalError> {
        let mut lhs = self.parse_and()?;
        while self.eat(Sym::OrOr) {
            let rhs = self.parse_and()?;
            let depth = lhs.depth.max(rhs.depth) + 1;
            self.check_depth(depth)?;
            lhs = Node {
                expr: Expr::Or(Box::new(lhs.expr), Box::new(rhs.expr)),
                depth,
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Node, EvalError> {
        let mut lhs = self.parse_equality()?;
        while self.eat(Sym::AndAnd) {
            let rhs = self.parse_equality()?;
            let depth = lhs.depth.max(rhs.depth) + 1;
            self.check_depth(depth)?;
            lhs = Node {
                expr: Expr::And(Box::new(lhs.expr), Box::new(rhs.expr)),
                depth,
            };
        }
        Ok(lhs)
    }

    fn parse_equality(&mut self) -> Result<Node, EvalError> {
        let mut lhs = self.parse_relational()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Sym(Sym::Eq)) => BinOp::Eq,
                Some(Tok::Sym(Sym::Ne)) => BinOp::Ne,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_relational()?;
            lhs = self.binary(op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn parse_relational(&mut self) -> Result<Node, EvalError> {
        let mut lhs = self.parse_additive()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Sym(Sym::Lt)) => BinOp::Lt,
                Some(Tok::Sym(Sym::Le)) => BinOp::Le,
                Some(Tok::Sym(Sym::Gt)) => BinOp::Gt,
                Some(Tok::Sym(Sym::Ge)) => BinOp::Ge,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_additive()?;
            lhs = self.binary(op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn parse_additive(&mut self) -> Result<Node, EvalError> {
        let mut lhs = self.parse_multiplicative()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Sym(Sym::Plus)) => BinOp::Add,
                Some(Tok::Sym(Sym::Minus)) => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_multiplicative()?;
            lhs = self.binary(op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn parse_multiplicative(&mut self) -> Result<Node, EvalError> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Sym(Sym::Star)) => BinOp::Mul,
                Some(Tok::Sym(Sym::Slash)) => BinOp::Div,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = self.binary(op, lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Node, EvalError> {
        if self.recursion >= MAX_PARSE_DEPTH {
            return Err(self.recursion_too_deep());
        }
        self.recursion += 1;
        let result = self.parse_unary_inner();
        self.recursion -= 1;
        result
    }

    fn parse_unary_inner(&mut self) -> Result<Node, EvalError> {
        if self.eat(Sym::Not) {
            let inner = self.parse_unary()?;
            let depth = inner.depth + 1;
            self.check_depth(depth)?;
            return Ok(Node {
                expr: Expr::Not(Box::new(inner.expr)),
                depth,
            });
        }
        if self.eat(Sym::Minus) {
            let inner = self.parse_unary()?;
            let depth = inner.depth + 1;
            self.check_depth(depth)?;
            return Ok(Node {
                expr: Expr::Neg(Box::new(inner.expr)),
                depth,
            });
        }
        // 単項 `+`。JS の ToNumber 変換（`+true` → 1）ではなく恒等として扱う。
        // 実資産の出現 6 件（Nagi / Anzu の InitialVX・TargetX）はいずれも数値に
        // 適用されるため観測差はない（論理値に適用した場合は後段の型検査で Err）。
        if self.eat(Sym::Plus) {
            return self.parse_unary();
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Node, EvalError> {
        match self.bump() {
            Some(Tok::Num(n)) => Ok(Node {
                expr: Expr::Num(n),
                depth: 1,
            }),
            Some(Tok::Ident(name)) => {
                if name == "true" {
                    return Ok(Node {
                        expr: Expr::Bool(true),
                        depth: 1,
                    });
                }
                if name == "false" {
                    return Ok(Node {
                        expr: Expr::Bool(false),
                        depth: 1,
                    });
                }
                // ドットでつながった識別子列（mascot.environment.floor 等）。
                // 末尾要素の直後に `(` が続けばメソッド呼び出し
                // （mascot.environment.floor.isOn(mascot.anchor) / Math.random()）。
                let mut segs = vec![name];
                while self.eat(Sym::Dot) {
                    match self.bump() {
                        Some(Tok::Ident(seg)) => segs.push(seg),
                        _ => return Err(self.err("expected an identifier after `.`")),
                    }
                }
                if self.eat(Sym::LParen) {
                    let name = segs.pop().unwrap_or_default();
                    let args = self.parse_args()?;
                    let depth = args.iter().map(|a| a.depth).max().unwrap_or(0) + 1;
                    self.check_depth(depth)?;
                    Ok(Node {
                        expr: Expr::Method {
                            target: segs.join("."),
                            name,
                            args: args.into_iter().map(|a| a.expr).collect(),
                        },
                        depth,
                    })
                } else {
                    Ok(Node {
                        expr: Expr::Path(segs.join(".")),
                        depth: 1,
                    })
                }
            }
            Some(Tok::Sym(Sym::LParen)) => {
                // 括弧は AST ノードを増やさないため深さは加算しない。
                let node = self.parse_ternary()?;
                self.expect(Sym::RParen, "closing `)`")?;
                Ok(node)
            }
            Some(tok) => Err(self.err(format!("unexpected token: {tok:?}"))),
            None => Err(self.err("expression required but input ended")),
        }
    }

    fn parse_args(&mut self) -> Result<Vec<Node>, EvalError> {
        let mut args = Vec::new();
        if self.eat(Sym::RParen) {
            return Ok(args);
        }
        loop {
            args.push(self.parse_ternary()?);
            if self.eat(Sym::Comma) {
                continue;
            }
            self.expect(Sym::RParen, "closing `)` of argument list")?;
            return Ok(args);
        }
    }
}

pub(super) fn parse(source: &str) -> Result<Expr, EvalError> {
    let toks = lex(source).map_err(|message| EvalError {
        expr: source.to_string(),
        message,
    })?;
    let mut parser = Parser {
        toks,
        pos: 0,
        source,
        recursion: 0,
    };
    Ok(parser.parse_expr()?.expr)
}
