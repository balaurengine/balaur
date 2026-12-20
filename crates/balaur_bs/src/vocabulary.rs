//! The words this crate compares and the keys it reads, each spelled once.

#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod words {
    /// What a host function does besides answering, as the reference says it.
    pub(crate) mod effects {
        pub(crate) const READS: &str = "reads";
        pub(crate) const EXTERNAL: &str = "external";
        pub(crate) const DRAWS: &str = "draws";
        pub(crate) const CHANGES: &str = "changes";
        pub(crate) const FREES: &str = "frees";
        pub(crate) const CALLS: &str = "calls";
        /// A library function written in Balaur Script, whose body the checker reads.
        pub(crate) const SCRIPT: &str = "script";
    }
    pub(crate) mod builtins {
        pub(crate) const COLOR: &str = "color";
        pub(crate) const VEC2: &str = "vec2";
        pub(crate) const VEC3: &str = "vec3";
        pub(crate) const ASSERT: &str = "assert";
        pub(crate) const ASSERT_EQ: &str = "assert_eq";

        pub(crate) fn constructor(name: &str) -> Option<(&'static str, usize)> {
            match name {
                VEC2 => Some(("Vec2", 2)),
                VEC3 => Some(("Vec3", 3)),
                COLOR => Some(("Color", 4)),
                _ => None,
            }
        }
    }

    pub(crate) mod host_calls {
        /// The engine calls whose answer says a write was refused.
        pub(crate) const PATCHES: [&str; 2] =
            ["scene::patch_components", "scene::try_patch_components"];
        pub(crate) const CHILDREN: &str = "children";
        pub(crate) const COMPONENT_PROPERTY: &str = "component_property";
        pub(crate) const FREE: &str = "free";
        pub(crate) const GET_COMPONENT: &str = "get_component";
        pub(crate) const GET_NODE: &str = "get_node";
        pub(crate) const HAS_COMPONENT: &str = "has_component";
        pub(crate) const HAS_TAG: &str = "has_tag";
        pub(crate) const IS_VALID: &str = "is_valid";
        pub(crate) const NAME: &str = "name";
        pub(crate) const PARENT: &str = "parent";
        pub(crate) const PATH: &str = "path";
        pub(crate) const SET_NAME: &str = "set_name";
        pub(crate) const SET_VISIBLE: &str = "set_visible";
        pub(crate) const VISIBLE: &str = "visible";
        pub(crate) const VISIBLE_IN_TREE: &str = "visible_in_tree";
    }

    /// The modules the prelude writes, which a script calls by name.
    pub(crate) mod library {
        pub(crate) const AUDIO: &str = "audio";
        pub(crate) const ENCODING: &str = "encoding";
        pub(crate) const GEOMETRY_2D: &str = "geometry2d";
        pub(crate) const QUAT: &str = "quat";
        pub(crate) const RANDOM: &str = "random";
    }

    pub(crate) mod keywords {
        pub(crate) const ANY: &str = "any";
        pub(crate) const BOOL: &str = "bool";
        pub(crate) const BYTES: &str = "bytes";
        pub(crate) const FALSE: &str = "false";
        pub(crate) const FLOAT: &str = "float";
        pub(crate) const FN: &str = "fn";
        pub(crate) const IF: &str = "if";
        pub(crate) const INT: &str = "int";
        pub(crate) const MATCH: &str = "match";
        pub(crate) const NIL: &str = "nil";
        pub(crate) const SELF: &str = "self";
        pub(crate) const STR: &str = "str";
        pub(crate) const TRUE: &str = "true";
    }

    pub(crate) mod math {
        pub(crate) const ABS: &str = "abs";
        pub(crate) const ACOS: &str = "acos";
        pub(crate) const ASIN: &str = "asin";
        pub(crate) const ATAN: &str = "atan";
        pub(crate) const ATAN2: &str = "atan2";
        pub(crate) const CEIL: &str = "ceil";
        pub(crate) const COS: &str = "cos";
        pub(crate) const EXP: &str = "exp";
        pub(crate) const FLOOR: &str = "floor";
        pub(crate) const LN: &str = "ln";
        pub(crate) const LOG: &str = "log";
        pub(crate) const MAX: &str = "max";
        pub(crate) const MIN: &str = "min";
        pub(crate) const POW: &str = "pow";
        pub(crate) const SIN: &str = "sin";
        pub(crate) const SQRT: &str = "sqrt";
        pub(crate) const TAN: &str = "tan";
    }

    pub(crate) mod methods {
        pub(crate) const AS_BOOL: &str = "as_bool";
        pub(crate) const AS_FLOAT: &str = "as_float";
        pub(crate) const AS_INT: &str = "as_int";
        pub(crate) const AS_NODE: &str = "as_node";
        pub(crate) const AS_STR: &str = "as_str";
        pub(crate) const AS_BYTES: &str = "as_bytes";
        pub(crate) const BYTES: &str = "bytes";
        pub(crate) const CHARS: &str = "chars";
        pub(crate) const CHAR_AT: &str = "char_at";
        pub(crate) const CONTAINS: &str = "contains";
        pub(crate) const DEEP_COPY: &str = "deep_copy";
        pub(crate) const ENDS_WITH: &str = "ends_with";
        pub(crate) const FIND: &str = "find";
        pub(crate) const GET: &str = "get";
        pub(crate) const HAS: &str = "has";
        pub(crate) const INSERT: &str = "insert";
        pub(crate) const KEYS: &str = "keys";
        pub(crate) const KIND: &str = "kind";
        pub(crate) const LEN: &str = "len";
        pub(crate) const OR: &str = "or";
        pub(crate) const PARSE_FLOAT: &str = "parse_float";
        pub(crate) const PARSE_INT: &str = "parse_int";
        pub(crate) const POP: &str = "pop";
        pub(crate) const PUSH: &str = "push";
        pub(crate) const REMOVE: &str = "remove";
        pub(crate) const REPLACE: &str = "replace";
        pub(crate) const SET: &str = "set";
        pub(crate) const SLICE: &str = "slice";
        pub(crate) const SORTED: &str = "sorted";
        pub(crate) const SPLIT: &str = "split";
        pub(crate) const SPLIT_ONCE: &str = "split_once";
        pub(crate) const SPLIT_WORDS: &str = "split_words";
        pub(crate) const STARTS_WITH: &str = "starts_with";
        pub(crate) const TEXT: &str = "text";
        pub(crate) const TO_LOWER: &str = "to_lower";
        pub(crate) const TO_UPPER: &str = "to_upper";
        pub(crate) const TRIM: &str = "trim";
        pub(crate) const UNWRAP: &str = "unwrap";
        pub(crate) const VALUES: &str = "values";
        pub(crate) const VALUES_IN_ORDER: &str = "values_in_order";
        pub(crate) const WITHOUT_MARKS: &str = "without_marks";
    }

    /// The methods the engine calls on a script by name, which only a `pub` one answers.
    pub(crate) mod hooks {
        pub(crate) const FIXED_UPDATE: &str = "fixed_update";
        pub(crate) const INIT: &str = "init";
        /// The field the engine sets to the node a script sits on.
        pub(crate) const NODE_FIELD: &str = "node";
        pub(crate) const ON: &str = "on_";
        pub(crate) const UPDATE: &str = "update";
    }

    pub(crate) mod packages {
        pub(crate) const ADDONS: &str = "addons";
        pub(crate) const DEPS: &str = "deps";
    }

    pub(crate) mod convert {
        pub(crate) const VALUE: &str = "value";
    }

    pub(crate) mod general {
        pub(crate) const AWAIT: &str = "await";
        pub(crate) const ELSE: &str = "else";
        pub(crate) const FOR: &str = "for";
        pub(crate) const IN: &str = "in";
        pub(crate) const LET: &str = "let";
        pub(crate) const LOOP: &str = "loop";
        pub(crate) const RETURN: &str = "return";
        pub(crate) const WHILE: &str = "while";
    }

    pub(crate) mod parse {
        pub(crate) const ASYNC: &str = "async";
        pub(crate) const CLASS: &str = "class";
        pub(crate) const EVENT: &str = "event";
    }
}
