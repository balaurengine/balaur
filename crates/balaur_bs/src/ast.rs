#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    /// Bytes packed one to a byte, laid out as a `str` is; never changed in place.
    Bytes,
    Node,
    #[default]
    Void,
    Array(Box<Ty>),
    Struct(String),
    /// A value of any kind, inspected when the script runs.
    Any,
    /// `T?`: a `T`, or nil. Its slots are the `T`'s, then whether it is there.
    Optional(Box<Ty>),
    /// `fn(A, B) -> R`: a function named elsewhere, called later; no captures.
    /// Parameters, result, and which parameters are `&mut`.
    Fn(Vec<Ty>, Box<Ty>, Vec<bool>),
    /// `{ str: V }` or `{ int: V }`: a key's value, built in. Only the parser and
    /// the linker see one: before code is made each is the class the prelude's
    /// map is made into for that pair (`crate::maps`).
    Map(Box<Ty>, Box<Ty>),
}

impl Ty {
    pub(crate) fn is_heap(&self) -> bool {
        matches!(self, Ty::Str | Ty::Bytes | Ty::Array(_) | Ty::Any)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl BinOp {
    /// `&`, `|`, `^`, `<<` or `>>`: an operator on ints only.
    pub(crate) fn is_bitwise(self) -> bool {
        matches!(
            self,
            Self::BitAnd | Self::BitOr | Self::BitXor | Self::Shl | Self::Shr
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Debug)]
pub(crate) struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub(crate) enum Part {
    Text(String),
    Value(Expr),
}

#[derive(Clone, Debug)]
pub(crate) enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// `nil`: no value, as whatever `T?` the place it goes to wants.
    Nil,
    Interp(Vec<Part>),
    Var(String),
    SelfRef,
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Call(String, Vec<Expr>),
    Method(Box<Expr>, String, Vec<Expr>),
    Field(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    StructLit(String, Vec<(String, Expr)>),
    ArrayLit(Vec<Expr>),
    ArrayRepeat(Box<Expr>, Box<Expr>),
    /// `{k: v, ..}`, typed by where it goes.
    MapLit(Vec<(Expr, Expr)>),
    If(Box<Expr>, Block, Option<Block>),
    Cast(Box<Expr>, Ty),
    Await(Box<Expr>),
    /// The value a resumed `await` hands back, by await site; produced by the async lowering only.
    Resumed(Ty, u32),
    /// `match subject { pattern => value, .. }`; `enums::lower` makes it a
    /// `Block` before any code is made.
    Match(Box<Expr>, Vec<Arm>),
    /// A block as a value: a `match` arm's body, and what a `match` lowers to.
    Block(Block),
}

/// One `pattern => value` of a `match`.
#[derive(Clone, Debug)]
pub(crate) struct Arm {
    pub pattern: Pattern,
    pub body: Expr,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub(crate) enum Pattern {
    /// `_`: any value.
    Any,
    /// `other`: any value, bound to that name.
    Bind(String),
    /// `Shape::Circle(r)`, `Shape::Rect { w, h: height }` or `Shape::Empty`:
    /// the variant's path, and what each of its fields is bound to, by field
    /// (a position for a tuple variant); `_` binds nothing.
    Variant {
        path: String,
        binds: Vec<(String, String)>,
    },
    /// `"idle"`, `3`, `-1`, `true`, `nil` or a constant: a value the subject equals.
    Value(Expr),
    /// `a | b`: any one of its alternatives, none of which binds a name.
    Or(Vec<Pattern>),
}

/// `enum Shape { Circle(float), Rect { w: float, h: float }, Empty }`.
#[derive(Clone, Debug)]
pub(crate) struct EnumDecl {
    pub name: String,
    pub variants: Vec<Variant>,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub(crate) struct Variant {
    pub name: String,
    /// Its fields, in order: `0`, `1`.. for a tuple variant.
    pub fields: Vec<(String, Ty)>,
    /// `Circle(float)` rather than `Rect { w: float }`.
    pub tuple: bool,
    pub pos: Pos,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Stmt {
    pub kind: StmtKind,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub(crate) enum StmtKind {
    Let {
        name: String,
        ty: Option<Ty>,
        init: Expr,
    },
    Assign {
        target: Expr,
        op: Option<BinOp>,
        value: Expr,
    },
    Expr(Expr),
    While {
        cond: Expr,
        body: Block,
    },
    Loop(Block),
    ForRange {
        var: String,
        from: Expr,
        to: Expr,
        body: Block,
    },
    ForEach {
        var: String,
        items: Expr,
        body: Block,
    },
    Return(Option<Expr>),
    Break,
    Continue,
}

#[derive(Clone, Debug)]
pub(crate) struct Param {
    pub name: String,
    pub ty: Ty,
    /// `&mut T`: the caller's own value, which gets the callee's writes.
    pub by_ref: bool,
    pub pos: Pos,
}

/// A struct field; a `pub` one is what a scene may tune.
#[derive(Clone, Debug)]
pub(crate) struct Field {
    pub name: String,
    pub ty: Ty,
    pub public: bool,
    /// `internal`: every file of its package may name it.
    pub internal: bool,
    pub required: bool,
    pub default: Option<Expr>,
    pub pos: Pos,
    /// The `///` lines above it, as one line.
    pub doc: String,
}

impl Field {
    pub(crate) fn may_omit(&self) -> bool {
        self.default.is_some() || (!self.required && matches!(self.ty, Ty::Optional(_) | Ty::Any))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FnDecl {
    pub name: String,
    pub owner: Option<String>,
    pub public: bool,
    /// `internal`: every file of its package may name it.
    pub internal: bool,
    pub is_async: bool,
    pub params: Vec<Param>,
    pub ret: Ty,
    pub body: Block,
    pub pos: Pos,
}

impl FnDecl {
    /// Its signature alone, the body left empty and never copied.
    pub(crate) fn without_body(&self) -> FnDecl {
        FnDecl {
            name: self.name.clone(),
            owner: self.owner.clone(),
            public: self.public,
            internal: self.internal,
            is_async: self.is_async,
            params: self.params.clone(),
            ret: self.ret.clone(),
            body: Block::default(),
            pos: self.pos,
        }
    }
    pub(crate) fn key(&self) -> String {
        match &self.owner {
            Some(o) => format!("{o}.{}", self.name),
            None => self.name.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ExternDecl {
    pub name: String,
    pub is_async: bool,
    pub params: Vec<Param>,
    pub ret: Ty,
    pub pos: Pos,
}

/// `event scored;`: a name the file's node sends, described by the `///`
/// lines above it.
#[derive(Clone, Debug)]
pub(crate) struct EventDecl {
    pub name: String,
    pub doc: String,
    pub pos: Pos,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Program {
    pub structs: Vec<(String, Vec<Field>)>,
    /// The structs declared `class`: one counted object on the heap, which
    /// every holder shares, rather than a value each holder copies.
    pub classes: Vec<String>,
    pub fns: Vec<FnDecl>,
    pub externs: Vec<ExternDecl>,
    pub consts: Vec<(String, Expr)>,
    /// Where each struct and const is declared, for an editor's go-to.
    pub decls: Vec<(String, Pos)>,
    /// `use name;`, in order.
    pub uses: Vec<(String, Pos)>,
    /// The file's own `event`s, in order; a linked module's stay its own.
    pub events: Vec<EventDecl>,
    /// Every item declared without `pub`, and whether it is `internal`.
    pub kept: Vec<(String, bool)>,
    /// Each linked module's file, by the name it is used as; the root's under "".
    pub files: Vec<(String, String)>,
    /// Who may name what, once the modules are linked.
    pub reach: crate::reach::Reach,
    /// The modules linked in, by the name each is used as.
    pub linked: Vec<String>,
    /// A linked function's key, and the file it came from.
    pub origin: Vec<(String, String)>,
    /// A linked class's name, and the file that declares it.
    pub class_origin: Vec<(String, String)>,
    /// Functions compiled in only once a call reaches them: the prelude's.
    pub lazy: Vec<std::rc::Rc<FnDecl>>,
    /// Each `enum`, also in `structs` as the struct that holds it: what
    /// `enums::lower` reads a variant's constructor and a `match` by.
    pub enums: Vec<EnumDecl>,
}
