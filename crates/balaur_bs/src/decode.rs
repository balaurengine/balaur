//! Specializes checked decoding for the record named at each call site.

use crate::Error;
use crate::ast::{
    BinOp, Block, Expr, ExprKind, Field, FnDecl, Param, Pos, Program, Stmt, StmtKind, Ty,
};
use crate::modules::{self, Rename};
use std::cell::RefCell;

pub(crate) const DECODE: &str = "types::decode";
pub(crate) const JSON_DECODE: &str = "json::decode";
const VALUE: &str = "value";
const ERRORS: &str = "errors";
const RAW: &str = "#raw";
const CHECKED: &str = "#checked";
pub(crate) const DECODE_ERROR: &str = "DecodeError";
pub(crate) const CHECKED_DATA: &str = "CheckedDecodeData";

type Structs = [(String, Vec<Field>)];

#[derive(Default)]
struct Generated {
    records: Vec<(String, Vec<Field>)>,
    functions: Vec<FnDecl>,
    decoders: Vec<(String, bool)>,
    error: Option<Error>,
}

struct Lowering<'a> {
    structs: &'a Structs,
    classes: &'a [String],
    enums: &'a [crate::ast::EnumDecl],
    generated: RefCell<Generated>,
}

pub(crate) fn lower(prog: &mut Program) -> Result<(), Error> {
    let pass = Lowering {
        structs: &prog.structs,
        classes: &prog.classes,
        enums: &prog.enums,
        generated: RefCell::default(),
    };
    for function in &mut prog.fns {
        modules::block(&pass, &mut Vec::new(), &mut function.body);
    }
    let generated = pass.generated.into_inner();
    if let Some(error) = generated.error {
        return Err(error);
    }
    prog.structs.extend(generated.records);
    prog.fns.extend(generated.functions);
    Ok(())
}

impl Rename for Lowering<'_> {
    fn func(&self, _: &str) -> Option<String> {
        None
    }
    fn value(&self, _: &str) -> Option<String> {
        None
    }
    fn strukt(&self, _: &str) -> Option<String> {
        None
    }

    fn call(&self, name: &mut String, args: &mut Vec<Expr>, pos: Pos) {
        if !matches!(name.as_str(), DECODE | JSON_DECODE) {
            return;
        }
        let mut generated = self.generated.borrow_mut();
        if generated.error.is_some() {
            return;
        }
        match self.specialize(&mut generated, name, args, pos) {
            Ok(function) => {
                *name = function;
                args.remove(0);
            }
            Err(error) => generated.error = Some(error),
        }
    }
}

impl Lowering<'_> {
    fn specialize(
        &self,
        generated: &mut Generated,
        call: &str,
        args: &[Expr],
        pos: Pos,
    ) -> Result<String, Error> {
        let [
            Expr {
                kind: ExprKind::Var(record),
                ..
            },
            _,
        ] = args
        else {
            return Err(Error {
                pos,
                msg: format!("write `{call}(Record, input)` with a struct name"),
            });
        };
        let index = if let Some(index) = generated.decoders.iter().position(|(ty, _)| ty == record)
        {
            index
        } else {
            self.make_decoder(generated, record, pos)?
        };
        let name = format!("#decode_{index}");
        if call == DECODE {
            return Ok(name);
        }
        let json = format!("#decode_json_{index}");
        if !generated.decoders[index].1 {
            let result = format!("#decoded_{index}");
            generated.functions.push(wrapper(
                &json,
                &result,
                Ty::Str,
                invoke("types::#parse_json", vec![var(RAW)]),
                Block {
                    tail: Some(Box::new(invoke(&name, vec![checked(VALUE)]))),
                    ..Block::default()
                },
            ));
            generated.decoders[index].1 = true;
        }
        Ok(json)
    }

    fn make_decoder(
        &self,
        generated: &mut Generated,
        record: &str,
        pos: Pos,
    ) -> Result<usize, Error> {
        let ty = Ty::Struct(record.into());
        let shape = self
            .shape(&ty, &mut Vec::new())
            .map_err(|msg| Error { pos, msg })?;
        let index = generated.decoders.len();
        let name = format!("#decode_{index}");
        let result = format!("#decoded_{index}");
        generated.records.push((
            result.clone(),
            vec![
                field_decl(VALUE, Ty::Optional(Box::new(ty.clone()))),
                field_decl(ERRORS, Ty::Array(Box::new(Ty::Struct(DECODE_ERROR.into())))),
            ],
        ));
        let checked = invoke(
            "types::#decode_record",
            vec![
                var(RAW),
                shape,
                text(record.rsplit("::").next().unwrap_or(record)),
            ],
        );
        let success = Block {
            stmts: vec![bind(VALUE, ty, self::checked(VALUE))],
            tail: Some(Box::new(output(
                &result,
                vec![(VALUE, var(VALUE)), (ERRORS, self::checked(ERRORS))],
            ))),
        };
        generated
            .functions
            .push(wrapper(&name, &result, Ty::Any, checked, success));
        generated.decoders.push((record.into(), false));
        Ok(index)
    }

    fn shape<'a>(&'a self, ty: &'a Ty, stack: &mut Vec<&'a str>) -> Result<Expr, String> {
        let shape = match ty {
            Ty::Any => vec![text("any")],
            Ty::Int => vec![text("int")],
            Ty::Float => vec![text("float")],
            Ty::Bool => vec![text("bool")],
            Ty::Str => vec![text("str")],
            Ty::Array(item) => vec![text("list"), self.shape(item, stack)?],
            Ty::Map(key, item) if **key == Ty::Str => vec![text("map"), self.shape(item, stack)?],
            Ty::Optional(item) => vec![text("optional"), self.shape(item, stack)?],
            Ty::Struct(name) => {
                if self.classes.contains(name) || self.enums.iter().any(|e| e.name == *name) {
                    return Err(format!("checked decoding needs a struct, found `{name}`"));
                }
                if stack.contains(&name.as_str()) {
                    return Err(format!(
                        "checked decoding cannot use recursive struct `{name}`"
                    ));
                }
                let (_, fields) = self
                    .structs
                    .iter()
                    .find(|(key, _)| key == name)
                    .ok_or_else(|| format!("unknown decode struct `{name}`"))?;
                stack.push(name);
                let fields = fields
                    .iter()
                    .map(|field| {
                        Ok(list(vec![
                            text(&field.name),
                            self.shape(&field.ty, stack)?,
                            at(ExprKind::Bool(!field.may_omit())),
                            // copy: The generated decoder holds the struct's literal default.
                            field.default.clone().unwrap_or_else(|| at(ExprKind::Nil)),
                        ]))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                stack.pop();
                vec![text("record"), list(fields)]
            }
            _ => {
                return Err(format!(
                    "checked decoding does not support {}",
                    crate::codegen::show(ty)
                ));
            }
        };
        Ok(list(shape))
    }
}

fn at(kind: ExprKind) -> Expr {
    Expr {
        kind,
        pos: Pos::default(),
    }
}

fn text(value: &str) -> Expr {
    at(ExprKind::Str(value.into()))
}
fn list(items: Vec<Expr>) -> Expr {
    at(ExprKind::ArrayLit(items))
}
fn var(name: &str) -> Expr {
    at(ExprKind::Var(name.into()))
}
fn checked(field: &str) -> Expr {
    at(ExprKind::Field(Box::new(var(CHECKED)), field.into()))
}

fn field_decl(name: &str, ty: Ty) -> Field {
    Field {
        name: name.into(),
        ty,
        public: true,
        internal: false,
        required: false,
        default: None,
        pos: Pos::default(),
        doc: String::new(),
    }
}

fn bind(name: &str, ty: Ty, init: Expr) -> Stmt {
    Stmt {
        kind: StmtKind::Let {
            name: name.into(),
            ty: Some(ty),
            init,
        },
        pos: Pos::default(),
    }
}

fn invoke(name: &str, args: Vec<Expr>) -> Expr {
    at(ExprKind::Call(name.into(), args))
}

fn output(result: &str, fields: Vec<(&str, Expr)>) -> Expr {
    at(ExprKind::StructLit(
        result.into(),
        fields
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect(),
    ))
}

fn wrapper(name: &str, result: &str, input: Ty, parsed: Expr, success: Block) -> FnDecl {
    let error = at(ExprKind::Bin(
        BinOp::Gt,
        Box::new(at(ExprKind::Method(
            Box::new(checked(ERRORS)),
            "len".into(),
            vec![],
        ))),
        Box::new(at(ExprKind::Int(0))),
    ));
    let fail = Block {
        tail: Some(Box::new(output(result, vec![(ERRORS, checked(ERRORS))]))),
        ..Block::default()
    };
    FnDecl {
        name: name.into(),
        owner: None,
        public: false,
        internal: false,
        is_async: false,
        params: vec![Param {
            name: RAW.into(),
            ty: input,
            by_ref: false,
            pos: Pos::default(),
        }],
        ret: Ty::Struct(result.into()),
        body: Block {
            stmts: vec![bind(CHECKED, Ty::Struct(CHECKED_DATA.into()), parsed)],
            tail: Some(Box::new(at(ExprKind::If(
                Box::new(error),
                fail,
                Some(success),
            )))),
        },
        pos: Pos::default(),
    }
}
