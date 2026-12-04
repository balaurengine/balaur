//! `assert(condition, message)` and `assert_eq(left, right, message)`: a
//! failed one ends the call through the host's `__fail` with its message,
//! line and column, which a test runner reports. The message is built only
//! when the assertion fails.

use super::func::{FnGen, R, err};
use crate::ast::{BinOp, Block, Expr, ExprKind, Part, Pos, Stmt, StmtKind, Ty};
use crate::vocabulary::words::builtins::{ASSERT, ASSERT_EQ};
use wasm_encoder::{BlockType, Instruction as I};

impl FnGen<'_> {
    /// The code of a call to `assert` or `assert_eq`; `None` for any other.
    pub(crate) fn assertion(&mut self, name: &str, args: &[Expr], pos: Pos) -> R<Option<Ty>> {
        if !matches!(name, ASSERT | ASSERT_EQ) {
            return Ok(None);
        }
        match name {
            ASSERT => self.assert(args, pos)?,
            _ => self.assert_eq(args, pos)?,
        }
        Ok(Some(Ty::Void))
    }

    fn assert(&mut self, args: &[Expr], pos: Pos) -> R<()> {
        let (condition, message) = match args {
            [condition] => (condition, None),
            [condition, message] => (condition, Some(message)),
            _ => return err(pos, "`assert` takes a condition, and a message"),
        };
        self.args(&[Ty::Bool], std::slice::from_ref(condition), pos, ASSERT)?;
        self.emit([I::I32Eqz, I::If(BlockType::Empty)]);
        match message {
            Some(message) => {
                self.host_args(&[Ty::Str], &[message], pos, ASSERT)?;
            }
            None => self.e(I::I32Const(0)),
        }
        self.emit([
            I::I32Const(pos.line as i32),
            I::I32Const(pos.col as i32),
            I::Call(self.g.imp.fail),
            I::Unreachable,
            I::End,
        ]);
        Ok(())
    }

    // Each side is read once, into a local of its own, and the message says
    // both: `{ let l = a; let r = b; assert(l == r, "{l} != {r}: m") }`.
    fn assert_eq(&mut self, args: &[Expr], pos: Pos) -> R<()> {
        let (left, right, message) = match args {
            [left, right] => (left, right, None),
            [left, right, message] => (left, right, Some(message)),
            _ => {
                return err(
                    pos,
                    "`assert_eq` takes the two values it compares, and a message",
                );
            }
        };
        let at = |kind| Expr { kind, pos };
        let named = |side: &str| format!("__{side}_{}_{}", pos.line, pos.col);
        let (l, r) = (named("left"), named("right"));
        let bind = |name: &String, init: &Expr| Stmt {
            kind: StmtKind::Let {
                name: name.clone(),
                ty: None,
                init: init.clone(),
            },
            pos,
        };
        let var = |name: &String| at(ExprKind::Var(name.clone()));
        let mut parts = vec![
            Part::Value(var(&l)),
            Part::Text(" != ".into()),
            Part::Value(var(&r)),
        ];
        if let Some(message) = message {
            parts.push(Part::Text(": ".into()));
            parts.push(Part::Value(message.clone()));
        }
        let same = at(ExprKind::Bin(
            BinOp::Eq,
            Box::new(var(&l)),
            Box::new(var(&r)),
        ));
        let check = at(ExprKind::Call(
            ASSERT.into(),
            vec![same, at(ExprKind::Interp(parts))],
        ));
        let block = Block {
            stmts: vec![
                bind(&l, left),
                bind(&r, right),
                Stmt {
                    kind: StmtKind::Expr(check),
                    pos,
                },
            ],
            tail: None,
        };
        self.expr(&at(ExprKind::Block(block)))?;
        Ok(())
    }
}
