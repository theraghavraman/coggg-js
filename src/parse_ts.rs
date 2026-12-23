//! TypeScript: types are read and left out, so that TypeScript files run as
//! they are. Nothing is checked. Enums become objects; namespaces that hold
//! code are not supported (as with `erasableSyntaxOnly`).

use crate::ast::*;
use crate::lexer::{P, T};
use crate::names as n;
use crate::parser::*;
use crate::string::{Atom, JsStr};

impl Parser<'_> {
    fn is_text(&self, s: &str) -> bool {
        !self.tok.odd && matches!(self.tok.t, T::Name(a) if self.atoms.str(a).eq_str(s))
    }

    /// `>`, which may be the first character of `>>` or `>=`.
    fn close_angle(&mut self) -> PResult<()> {
        if self.eat(P::Gt)? {
            return Ok(());
        }
        if let T::P(P::Shr | P::UShr | P::Ge | P::ShrEq | P::UShrEq) = self.tok.t {
            self.lx.pos = self.tok.start as usize + 1;
            self.tok = self.lx.next(self.atoms)?;
            return Ok(());
        }
        self.unexpected()
    }

    /// Skip a bracket and everything up to the one that closes it.
    fn skip_group(&mut self) -> PResult<()> {
        self.deep()?;
        self.bump()?;
        loop {
            match &self.tok.t {
                T::P(P::LBrace | P::LParen | P::LBracket) => self.skip_group()?,
                T::P(P::RBrace | P::RParen | P::RBracket) => {
                    self.bump()?;
                    return Ok(());
                }
                T::Template(..) => self.skip_template()?,
                T::Eof => return self.unexpected(),
                _ => {
                    self.bump()?;
                }
            }
        }
    }

    fn skip_template(&mut self) -> PResult<()> {
        while let T::Template(_, _, last) = self.tok.t {
            self.bump()?;
            if last {
                break;
            }
            self.ts_type()?;
            if !self.is(P::RBrace) {
                return self.unexpected();
            }
            self.lx.pos = self.tok.start as usize + 1;
            self.tok.t = self.lx.template()?;
        }
        Ok(())
    }

    pub(crate) fn ts_type_params(&mut self) -> PResult<()> {
        if !self.eat(P::Lt)? {
            return Ok(());
        }
        while !self.is(P::Gt) {
            while matches!(self.tok.t, T::Name(a) if a != n::EXTENDS) {
                self.bump()?;
            }
            if self.eat_word(n::EXTENDS)? {
                self.ts_type()?;
            }
            if self.eat(P::Assign)? {
                self.ts_type()?;
            }
            if !self.eat(P::Comma)? {
                break;
            }
        }
        self.close_angle()
    }

    pub(crate) fn ts_type_args(&mut self) -> PResult<()> {
        self.want(P::Lt)?;
        loop {
            self.ts_type()?;
            if !self.eat(P::Comma)? {
                break;
            }
        }
        self.close_angle()
    }

    pub(crate) fn ts_return_type(&mut self) -> PResult<()> {
        self.ts_type()
    }

    pub(crate) fn ts_type(&mut self) -> PResult<()> {
        self.deep()?;
        if !self.eat(P::Pipe)? {
            self.eat(P::Amp)?;
        }
        loop {
            self.ts_postfix()?;
            if !self.eat(P::Pipe)? && !self.eat(P::Amp)? {
                break;
            }
        }
        if self.is_word(n::EXTENDS) && !self.tok.nl {
            self.bump()?;
            self.ts_type()?;
            if self.eat(P::Question)? {
                self.ts_type()?;
                self.want(P::Colon)?;
                self.ts_type()?;
            }
        }
        Ok(())
    }

    fn ts_postfix(&mut self) -> PResult<()> {
        self.ts_primary()?;
        while self.is(P::LBracket) && !self.tok.nl {
            self.skip_group()?;
        }
        Ok(())
    }

    fn ts_primary(&mut self) -> PResult<()> {
        match self.tok.t {
            T::P(P::LBrace | P::LBracket) => self.skip_group(),
            T::P(P::LParen) => {
                self.skip_group()?;
                if self.eat(P::Arrow)? {
                    self.ts_type()?;
                }
                Ok(())
            }
            T::P(P::Lt) => {
                self.ts_type_params()?;
                self.ts_primary()
            }
            T::P(P::Minus) => {
                self.bump()?;
                self.bump()?;
                Ok(())
            }
            T::Str(_) | T::Num(_) | T::Big(_) => {
                self.bump()?;
                Ok(())
            }
            T::Template(..) => self.skip_template(),
            T::Name(n::NEW) => {
                self.bump()?;
                self.ts_primary()
            }
            T::Name(n::TYPEOF) => {
                self.bump()?;
                self.ts_primary()
            }
            T::Name(n::IMPORT) => {
                self.bump()?;
                self.skip_group()?;
                self.ts_name_rest()
            }
            T::Name(a) => {
                let s = self.atoms.str(a).to_rust();
                let first = self.bump()?;
                let prefix = matches!(
                    s.as_str(),
                    "keyof" | "unique" | "readonly" | "infer" | "asserts" | "abstract"
                );
                let more = !self.tok.nl
                    && match self.tok.t {
                        T::Name(b) => {
                            b != n::EXTENDS
                                && !["is", "as", "satisfies"]
                                    .iter()
                                    .any(|w| self.atoms.str(b).eq_str(w))
                        }
                        T::P(P::LBrace | P::LBracket | P::LParen) | T::Str(_) => true,
                        _ => false,
                    };
                if prefix && more && !first.odd {
                    return self.ts_postfix();
                }
                if self.is_text("is") && !self.tok.nl {
                    self.bump()?;
                    return self.ts_type();
                }
                self.ts_name_rest()
            }
            _ => self.unexpected(),
        }
    }

    /// `.b.c<T>`
    fn ts_name_rest(&mut self) -> PResult<()> {
        while self.eat(P::Dot)? {
            self.bump()?;
        }
        if self.is(P::Lt) && !self.tok.nl {
            self.ts_type_args()?;
        }
        Ok(())
    }

    /// `x as T`, `x satisfies T`.
    pub(crate) fn ts_as(&mut self) -> PResult<bool> {
        if self.tok.nl || !(self.is_word(n::AS) || self.is_text("satisfies")) {
            return Ok(false);
        }
        self.bump()?;
        if !self.eat_word(n::CONST)? {
            self.ts_type()?;
        }
        Ok(true)
    }

    /// `<T>` between a function and its arguments.
    pub(crate) fn ts_call_types(&mut self) -> bool {
        if !self.is(P::Lt) {
            return false;
        }
        self.attempt(|p| {
            p.ts_type_args()?;
            let ok = match p.tok.t {
                T::P(q) => !matches!(
                    q,
                    P::Lt
                        | P::Gt
                        | P::Plus
                        | P::Minus
                        | P::LBrace
                        | P::LBracket
                        | P::Bang
                        | P::Tilde
                ),
                T::Template(..) | T::Eof => true,
                _ => p.tok.nl,
            };
            if ok {
                Ok(())
            } else {
                p.unexpected()
            }
        })
        .is_some()
    }

    /// An arrow function with types, if one begins here.
    pub(crate) fn ts_arrow(&mut self, pos: u32, is_async: bool) -> PResult<Option<Expr>> {
        let at = self.tok.start;
        if self.not_arrow.contains(&at) {
            return Ok(None);
        }
        let head = self.attempt(|p| {
            p.ts_type_params()?;
            p.want(P::LParen)?;
            let (mut params, mut rest) = (Vec::new(), None);
            while !p.is(P::RParen) {
                if p.eat(P::Ellipsis)? {
                    let r = p.binding_target()?;
                    if p.eat(P::Colon)? {
                        p.ts_type()?;
                    }
                    rest = Some(r);
                    break;
                }
                params.push(p.binding_element()?);
                if !p.is(P::RParen) {
                    p.want(P::Comma)?;
                }
            }
            p.want(P::RParen)?;
            let typed = p.eat(P::Colon)?;
            if typed {
                p.ts_return_type()?;
            }
            if !p.is(P::Arrow) || p.tok.nl {
                return p.unexpected();
            }
            if typed && p.ts_in_yes {
                // `a ? (b) : c => d` is no arrow function `(b): c => d`.
                let e = p.arrow(pos, params, rest, is_async)?;
                if !p.is(P::Colon) {
                    return p.unexpected();
                }
                return Ok(Err(e));
            }
            Ok(Ok((params, rest)))
        });
        match head {
            Some(Ok((params, rest))) => Ok(Some(self.arrow(pos, params, rest, is_async)?)),
            Some(Err(e)) => Ok(Some(e)),
            None => {
                self.not_arrow.insert(at);
                Ok(None)
            }
        }
    }

    /// `private`, `readonly` and so on before a parameter or member. Says
    /// whether there were any, and whether what follows exists only for the
    /// type checker.
    pub(crate) fn ts_modifiers(&mut self) -> PResult<(bool, bool)> {
        let (mut any, mut absent) = (false, false);
        loop {
            let T::Name(a) = self.tok.t else {
                return Ok((any, absent));
            };
            let s = self.atoms.str(a).to_rust();
            let gone = matches!(s.as_str(), "declare" | "abstract");
            let known = matches!(
                s.as_str(),
                "public" | "private" | "protected" | "readonly" | "override"
            );
            if !(gone || known) || !self.modifies()? {
                return Ok((any, absent));
            }
            self.bump()?;
            any |= known && s != "override";
            absent |= gone;
        }
    }

    /// `[key: string]: T` in a class.
    pub(crate) fn ts_index_signature(&mut self) -> PResult<bool> {
        if !self.is(P::LBracket) {
            return Ok(false);
        }
        let found = self.attempt(|p| {
            p.bump()?;
            p.bump()?;
            p.want(P::Colon)?;
            p.ts_type()?;
            p.want(P::RBracket)?;
            p.want(P::Colon)?;
            p.ts_type()?;
            p.semicolon()
        });
        Ok(found.is_some())
    }

    /// Skip a declaration that ends with a line or a semicolon, or with the
    /// brace that closes it.
    fn skip_declaration(&mut self) -> PResult<()> {
        loop {
            match self.tok.t {
                T::P(P::LBrace) => {
                    self.skip_group()?;
                    if !self.is(P::Pipe) && !self.is(P::Amp) {
                        self.eat(P::Semi)?;
                        return Ok(());
                    }
                }
                T::P(P::LParen | P::LBracket) => self.skip_group()?,
                T::P(P::Semi) => {
                    self.bump()?;
                    return Ok(());
                }
                T::P(P::RBrace) | T::Eof => return Ok(()),
                _ => {
                    self.bump()?;
                }
            }
            if self.tok.nl && matches!(self.tok.t, T::Name(_) | T::Eof) {
                return Ok(());
            }
        }
    }

    pub(crate) fn ts_statement(&mut self, list: bool) -> PResult<Option<Stmt>> {
        let pos = self.tok.start;
        let T::Name(a) = self.tok.t else {
            return Ok(None);
        };
        let word = self.atoms.str(a).to_rust();
        let known = matches!(
            word.as_str(),
            "interface" | "type" | "declare" | "abstract" | "enum" | "namespace" | "module"
        );
        if !known {
            return Ok(None);
        }
        let next = self.peek()?;
        let named = matches!(next.t, T::Name(_)) && !next.nl;
        let empty = Ok(Some(Stmt { pos, s: S::Empty }));
        match word.as_str() {
            "enum" if named => self.ts_enum(pos).map(Some),
            "interface" if named => {
                self.bump()?;
                self.bump()?;
                self.ts_type_params()?;
                if self.eat_word(n::EXTENDS)? {
                    self.ts_type()?;
                    while self.eat(P::Comma)? {
                        self.ts_type()?;
                    }
                }
                self.skip_group()?;
                empty
            }
            "type" if named => {
                self.bump()?;
                self.bump()?;
                self.ts_type_params()?;
                self.want(P::Assign)?;
                self.ts_type()?;
                self.semicolon()?;
                empty
            }
            "declare" if named => {
                self.bump()?;
                self.bump()?;
                self.skip_declaration()?;
                empty
            }
            "abstract" if next.t == T::Name(n::CLASS) => {
                self.bump()?;
                self.statement(list).map(Some)
            }
            "namespace" | "module" if named => {
                self.err("TypeScript namespaces are not supported", pos)
            }
            _ => Ok(None),
        }
    }

    /// After `export`.
    pub(crate) fn ts_export(&mut self, pos: u32) -> PResult<Option<Stmt>> {
        let next = self.peek()?;
        let constant = self.is_word(n::CONST) && next.t == T::Name(n::ENUM);
        if constant || self.is_word(n::ENUM) {
            if constant {
                self.bump()?;
            }
            let s = self.ts_enum(pos)?;
            if let S::Decl(_, d) = &s.s {
                if let Pat::Ident(a, _) = d[0].0 {
                    self.add_export(Export::Local { local: a, name: a }, pos)?;
                }
            }
            return Ok(Some(s));
        }
        if self.is_text("abstract") && next.t == T::Name(n::CLASS) {
            self.bump()?;
            return Ok(None);
        }
        if self.is_text("type") && matches!(next.t, T::P(P::LBrace | P::Star)) {
            self.bump()?;
            while !matches!(self.tok.t, T::P(P::Semi) | T::Eof) {
                if self.is(P::LBrace) {
                    self.skip_group()?;
                } else {
                    self.bump()?;
                }
                if self.tok.nl && !self.is_word(n::FROM) {
                    break;
                }
            }
            self.eat(P::Semi)?;
            return Ok(Some(Stmt { pos, s: S::Empty }));
        }
        if self.is_text("interface") || self.is_text("type") || self.is_text("declare") {
            return self.ts_statement(true);
        }
        Ok(None)
    }

    /// `enum E { A, B = 5, C = "c" }` becomes an object.
    pub(crate) fn ts_enum(&mut self, pos: u32) -> PResult<Stmt> {
        self.bump()?;
        let (name, at) = self.binding_name()?;
        self.want(P::LBrace)?;
        let mut known: Vec<(Atom, E)> = Vec::new();
        let mut props = Vec::new();
        let mut next = Some(0.0);
        while !self.is(P::RBrace) {
            let here = self.tok.start;
            let key = match self.bump()?.t {
                T::Name(a) => a,
                T::Str(s) => self.atoms.intern(&s),
                _ => return self.err("Unexpected enum member", here),
            };
            let value = if self.eat(P::Assign)? {
                let e = self.assign()?;
                fold(&e, name, &known).unwrap_or(e.e)
            } else {
                match next {
                    Some(v) => E::Num(v),
                    None => return self.err("Enum member must have initializer.", here),
                }
            };
            next = match value {
                E::Num(v) => Some(v + 1.0),
                _ => None,
            };
            if let E::Num(v) = value {
                let s = JsStr::from(crate::conv::number_to_string(v));
                let back = match s.as_index() {
                    Some(i) => PropName::Index(i),
                    None => PropName::Name(self.atoms.intern(&s)),
                };
                let text = E::Str(self.atoms.str(key).clone());
                props.push(Prop::KeyValue(back, Expr { pos: here, e: text }));
            }
            known.push((key, value.clone()));
            let value = Expr {
                pos: here,
                e: value,
            };
            props.push(Prop::KeyValue(PropName::Name(key), value));
            if !self.is(P::RBrace) {
                self.want(P::Comma)?;
            }
        }
        self.bump()?;
        self.declare_var(name, at)?;
        let e = E::Object(props);
        let d = vec![(Pat::Ident(name, at), Some(Expr { pos, e }))];
        let s = S::Decl(DeclKind::Var, d);
        Ok(Stmt { pos, s })
    }
}

/// The value of an enum member that is known when it is read.
fn fold(e: &Expr, own: Atom, known: &[(Atom, E)]) -> Option<E> {
    let member = |a: Atom| known.iter().find(|k| k.0 == a).map(|k| k.1.clone());
    let num = |e: &Expr| match fold(e, own, known) {
        Some(E::Num(v)) => Some(v),
        _ => None,
    };
    match &e.e {
        E::Num(v) => Some(E::Num(*v)),
        E::Str(s) => Some(E::Str(s.clone())),
        E::Paren(i) => fold(i, own, known),
        E::Ident(a) => member(*a),
        E::Member(o, a, _) if matches!(o.e, E::Ident(x) if x == own) => member(*a),
        E::Unary(op, v) => {
            let v = num(v)?;
            Some(E::Num(match op {
                UnOp::Neg => -v,
                UnOp::Plus => v,
                UnOp::BitNot => !(v as i32) as f64,
                _ => return None,
            }))
        }
        E::Binary(op, a, b) => {
            if let (BinOp::Add, Some(E::Str(x)), Some(E::Str(y))) =
                (op, fold(a, own, known), fold(b, own, known))
            {
                return Some(E::Str(JsStr::concat(&x, &y)));
            }
            let (a, b) = (num(a)?, num(b)?);
            let (x, y) = (a as i32, b as i32);
            Some(E::Num(match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::Div => a / b,
                BinOp::Mod => a % b,
                BinOp::BitAnd => (x & y) as f64,
                BinOp::BitOr => (x | y) as f64,
                BinOp::BitXor => (x ^ y) as f64,
                BinOp::Shl => x.wrapping_shl(y as u32) as f64,
                BinOp::Shr => x.wrapping_shr(y as u32) as f64,
                BinOp::UShr => (x as u32).wrapping_shr(y as u32) as f64,
                _ => return None,
            }))
        }
        _ => None,
    }
}
