#[derive(Debug, Clone)]
pub struct Script {
    pub statements: Vec<Statement>,
}

#[derive(Debug, Clone)]
pub enum Statement {
    LetScalar { name: String, expr: Expr },
    LetTabular { name: String, query: TabularQuery },
    Query(TabularQuery),
}

#[derive(Debug, Clone)]
pub struct TabularQuery {
    pub source: TabularSource,
    pub operators: Vec<TabularOp>,
}

#[derive(Debug, Clone)]
pub enum TabularSource {
    Table(String),
    Union {
        withsource: Option<String>,
        targets: Vec<UnionTarget>,
    },
    Print(Vec<NamedExpr>),
    Range {
        column: String,
        from: Expr,
        to: Expr,
        step: Expr,
    },
}

#[derive(Debug, Clone)]
pub enum UnionTarget {
    Table(String),
    Wildcard(String),
    Subquery(Box<TabularQuery>),
}

#[derive(Debug, Clone)]
pub enum TabularOp {
    Where(Expr),
    Project(Vec<NamedExpr>),
    ProjectAway(Vec<String>),
    ProjectKeep(Vec<String>),
    ProjectRename(Vec<(String, String)>),
    ProjectReorder(Vec<String>),
    Extend(Vec<NamedExpr>),
    Summarize {
        aggs: Vec<NamedExpr>,
        by: Vec<NamedExpr>,
    },
    Sort(Vec<SortItem>),
    Top {
        count: Expr,
        by: SortItem,
    },
    Take(Expr),
    Count,
    Distinct(Vec<String>),
    DistinctAll,
    MvExpand {
        alias: Option<String>,
        expr: Expr,
    },
    Union {
        withsource: Option<String>,
        targets: Vec<UnionTarget>,
    },
    Search {
        case_sensitive: bool,
        term: Expr,
    },
}

#[derive(Debug, Clone)]
pub struct NamedExpr {
    pub alias: Option<String>,
    pub expr: Expr,
}

#[derive(Debug, Clone)]
pub struct SortItem {
    pub expr: Expr,
    pub asc: bool,
    pub nulls_first: Option<bool>,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    String(String),
    Timespan(i64),
    Ident(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    In {
        expr: Box<Expr>,
        list: Vec<Expr>,
        negated: bool,
        case_insensitive: bool,
    },
    Between {
        expr: Box<Expr>,
        low: Box<Expr>,
        high: Box<Expr>,
        negated: bool,
    },
    FieldAccess {
        expr: Box<Expr>,
        field: String,
    },
    IndexAccess {
        expr: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
    DynamicArray(Vec<Expr>),
    DynamicObject(Vec<(String, Expr)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Or,
    And,
    Eq,
    Neq,
    EqCi,
    NeqCi,
    Lt,
    Le,
    Gt,
    Ge,
    Contains,
    NotContains,
    ContainsCs,
    NotContainsCs,
    Has,
    NotHas,
    HasCs,
    NotHasCs,
    StartsWith,
    NotStartsWith,
    StartsWithCs,
    NotStartsWithCs,
    EndsWith,
    NotEndsWith,
    EndsWithCs,
    NotEndsWithCs,
    MatchesRegex,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}
