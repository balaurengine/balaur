//! The neutral value type and its conversions.
//!
//! Every binding argument in the engine passes through these, so a
//! mistake here is a mistake everywhere at once.

use balaur_script::{Args, FromArg, FromArgs, IntoValue, Module, NodeId, Value, expect_arity};

#[test]
fn numbers_convert_in_both_directions() {
    assert_eq!(i64::from_arg(Some(&Value::Int(7))).unwrap(), 7);
    assert!((f32::from_arg(Some(&Value::Num(1.5))).unwrap() - 1.5).abs() < f32::EPSILON);
    assert!((f64::from_arg(Some(&Value::Int(3))).unwrap() - 3.0).abs() < f64::EPSILON);
    assert_eq!(7i64.into_value(), Value::Int(7));
}

#[test]
fn an_integer_is_accepted_where_a_float_is_wanted() {
    assert!((f32::from_arg(Some(&Value::Int(2))).unwrap() - 2.0).abs() < f32::EPSILON);
    assert!(usize::from_arg(Some(&Value::Int(4))).is_ok());
}

#[test]
fn strings_and_bools_convert() {
    assert_eq!(
        String::from_arg(Some(&Value::Str("hi".into()))).unwrap(),
        "hi"
    );
    assert!(bool::from_arg(Some(&Value::Bool(true))).unwrap());
    assert_eq!("hi".into_value(), Value::Str("hi".into()));
    assert_eq!(().into_value(), Value::Nil);
}

#[test]
fn node_handles_survive_a_round_trip() {
    assert_eq!(NodeId::from_arg(Some(&Value::Node(9))).unwrap().0, 9);
    assert_eq!(NodeId(9).into_value(), Value::Node(9));
}

#[test]
fn a_wrong_type_says_what_it_expected() {
    let err = bool::from_arg(Some(&Value::Str("no".into())))
        .unwrap_err()
        .to_string();
    assert!(err.contains("bool"), "does not name the wanted type: {err}");
    assert!(
        err.contains("string"),
        "does not name the given type: {err}"
    );
}

#[test]
fn a_missing_argument_is_an_error_not_a_default() {
    assert!(i64::from_arg(None).is_err());
    assert!(String::from_arg(None).is_err());
    assert!(bool::from_arg(None).is_err());
}

#[test]
fn the_neutral_value_accepts_anything() {
    for v in [
        Value::Nil,
        Value::Int(1),
        Value::Map(vec![]),
        Value::List(vec![]),
    ] {
        assert_eq!(Value::from_arg(Some(&v)).unwrap(), v);
    }
}

#[test]
fn tuples_map_positionally() {
    let args = [Value::Int(1), Value::Str("two".into()), Value::Bool(true)];
    let (a, b, c) = <(i64, String, bool)>::from_args(&args).unwrap();
    assert_eq!((a, b.as_str(), c), (1, "two", true));
}

#[test]
fn extra_arguments_are_ignored_like_lua_does() {
    assert!(<()>::from_args(&[]).is_ok());
    assert!(<()>::from_args(&[Value::Int(1)]).is_ok());
    let (a,) = <(i64,)>::from_args(&[Value::Int(1), Value::Int(2)]).unwrap();
    assert_eq!(a, 1);
}

#[test]
fn a_trailing_optional_may_be_omitted() {
    assert_eq!(<Option<i64>>::from_args(&[]).unwrap(), None);
    assert_eq!(<Option<i64>>::from_args(&[Value::Int(5)]).unwrap(), Some(5));
    let (name, params) = <(String, Option<i64>)>::from_args(&[Value::Str("a".into())]).unwrap();
    assert_eq!((name.as_str(), params), ("a", None));
}

#[test]
fn too_few_arguments_for_a_tuple_is_an_error() {
    assert!(<(i64, i64)>::from_args(&[Value::Int(1)]).is_err());
}

#[test]
fn expect_arity_names_the_function_and_both_counts() {
    assert!(expect_arity(&[Value::Int(1)], 1, "f").is_ok());
    let err = expect_arity(&[], 2, "spawn").unwrap_err().to_string();
    assert!(
        err.contains("spawn") && err.contains('2'),
        "unhelpful: {err}"
    );
}

#[test]
fn vectors_and_colors_carry_their_components() {
    assert_eq!(Value::Vec2([1.0, 2.0]), Value::Vec2([1.0, 2.0]));
    assert_ne!(Value::Vec3([1.0, 2.0, 3.0]), Value::Vec3([1.0, 2.0, 4.0]));
    assert_ne!(Value::Vec2([1.0, 2.0]), Value::Vec3([1.0, 2.0, 0.0]));
}

#[test]
fn a_detached_module_accepts_registrations_and_discards_them() {
    struct Host;
    let mut m: Module<Host> = Module::detached("nowhere");
    m.function("f", |_: &Host, ()| Ok(1i64));
    m.constant("K", Value::Int(1));
    m.function_raw("raw", Box::new(|_, _| Ok(Value::Nil)));
}

// A backend's arguments are read where they lie: a number and a string
// never become values, and a nil is seen without building one.
#[test]
fn typed_arguments_read_without_building_values() {
    struct Slots;
    impl Args for Slots {
        fn len(&self) -> usize {
            4
        }
        fn int(&self, index: usize) -> Option<i64> {
            (index == 0).then_some(3)
        }
        fn num(&self, index: usize) -> Option<f64> {
            (index == 1).then_some(1.5)
        }
        fn text(&self, index: usize) -> Option<&str> {
            (index == 2).then_some("name")
        }
        fn is_nil(&self, index: usize) -> bool {
            index >= 3
        }
        fn value(&mut self, index: usize) -> Value {
            panic!("argument {index} was built as a value")
        }
    }
    let read = <(i64, f32, String, Option<Value>)>::read_args(&mut Slots).unwrap();
    assert_eq!(read, (3, 1.5, "name".to_string(), None));
}

// A backend may move a built argument out, so a binding reads each one once.
#[test]
fn a_typed_binding_reads_an_any_argument_once() {
    struct Held(Option<Value>);
    impl Args for Held {
        fn len(&self) -> usize {
            1
        }
        fn is_nil(&self, _: usize) -> bool {
            false
        }
        fn value(&mut self, index: usize) -> Value {
            self.0
                .take()
                .unwrap_or_else(|| panic!("argument {index} was read twice"))
        }
    }
    let list = Value::List(vec![Value::Int(1), Value::Int(2)]);
    let read = <Option<Value>>::read_args(&mut Held(Some(list.clone()))).unwrap();
    assert_eq!(read, Some(list));
}

#[test]
fn a_value_of_the_wrong_kind_names_both() {
    let err = String::from_arg(Some(&Value::Int(1))).unwrap_err();
    assert!(
        err.to_string().contains("expected string, got int"),
        "{err}"
    );
}

#[test]
fn a_handle_method_is_the_function_without_its_components_name() {
    use balaur_script::handle_method;
    for (component, function, method) in [
        ("softbody2d", "softbody_area", "area"),
        ("softbody3d", "add_softbody_force", "add_force"),
        ("softbody2d", "tear_softbody", "tear"),
        ("collider3d", "collider_mass_properties", "mass_properties"),
        ("state_machine", "set_state_machine_speed", "set_speed"),
    ] {
        assert_eq!(handle_method(component, function), method);
    }
}

#[test]
fn a_handle_method_keeps_a_name_that_only_resembles_its_components() {
    use balaur_script::handle_method;
    for (component, function) in [
        ("body2d", "apply_impulse"),
        ("softbody2d", "softbody"),
        ("body3d", "softbody_area"),
        ("states", "set_state"),
        ("state_machine", "machine_state"),
    ] {
        assert_eq!(handle_method(component, function), function);
    }
}

// Lends its one argument; moving it out would fail the test.
struct Lending(Value);

impl Args for Lending {
    fn len(&self) -> usize {
        1
    }
    fn lent(&self, index: usize) -> Option<&Value> {
        (index == 0).then_some(&self.0)
    }
    fn is_nil(&self, _index: usize) -> bool {
        false
    }
    fn value(&mut self, _index: usize) -> Value {
        panic!("a lent argument was moved out")
    }
}

struct Pair(i64, i64);

impl FromArg for Pair {
    fn from_arg(v: Option<&Value>) -> anyhow::Result<Self> {
        match v {
            Some(Value::List(items)) if let [Value::Int(a), Value::Int(b)] = items.as_slice() => {
                Ok(Pair(*a, *b))
            }
            _ => Err(anyhow::anyhow!("not a pair")),
        }
    }
}

#[test]
fn an_argument_the_backend_lends_is_read_without_moving_it_out() {
    let mut args = Lending(Value::List(vec![Value::Int(2), Value::Int(5)]));
    let pair = Pair::read(&mut args, 0).unwrap();
    assert_eq!((pair.0, pair.1), (2, 5));
}

fn called(
    module: &str,
    name: &str,
    declared: &balaur_script::Declared<()>,
    args: &[Value],
) -> anyhow::Result<Value> {
    let Some(balaur_script::Call::Typed(func)) = &declared.modules[module][name].call else {
        panic!("{name} is a typed binding");
    };
    func(&(), &mut balaur_script::Values(args))
}

#[test]
fn a_str_parameter_reads_the_scripts_text_empty_and_non_ascii_too() {
    let declared: std::rc::Rc<std::cell::RefCell<balaur_script::Declared<()>>> =
        std::rc::Rc::default();
    let mut m = Module::new("text", declared.clone());
    m.function("tag", |(): &(), (text, n): (&str, i64)| {
        Ok(format!("{text}#{n}:{}", text.chars().count()))
    });
    let declared = declared.borrow();
    for (text, said) in [("", "#1:0"), ("ţară ✓", "ţară ✓#1:6")] {
        let args = [Value::text(text), Value::Int(1)];
        assert_eq!(
            called("text", "tag", &declared, &args).unwrap(),
            Value::text(said)
        );
    }
    let err = called("text", "tag", &declared, &[Value::Int(1), Value::Int(1)]).unwrap_err();
    assert!(
        err.to_string().contains("expected string, got int"),
        "{err}"
    );
}

#[test]
fn an_optional_str_parameter_is_none_for_nil_and_the_text_otherwise() {
    let declared: std::rc::Rc<std::cell::RefCell<balaur_script::Declared<()>>> =
        std::rc::Rc::default();
    let mut m = Module::new("text", declared.clone());
    m.function("or_bot", |(): &(), name: Option<&str>| {
        Ok(name.unwrap_or("Bot").len())
    });
    let declared = declared.borrow();
    assert_eq!(
        called("text", "or_bot", &declared, &[]).unwrap(),
        Value::Int(3)
    );
    assert_eq!(
        called("text", "or_bot", &declared, &[Value::Nil]).unwrap(),
        Value::Int(3)
    );
    assert_eq!(
        called("text", "or_bot", &declared, &[Value::text("ăî")]).unwrap(),
        Value::Int(4)
    );
}

// A string the backend lends is read in place, and the arguments after it
// are still read: every argument is read out before any is lent.
#[test]
fn a_lent_str_leaves_the_arguments_after_it_readable() {
    struct Mixed(Option<Value>);
    impl Args for Mixed {
        fn len(&self) -> usize {
            2
        }
        fn text(&self, index: usize) -> Option<&str> {
            (index == 0).then_some("ţară")
        }
        fn is_nil(&self, _: usize) -> bool {
            false
        }
        fn value(&mut self, index: usize) -> Value {
            assert_eq!(index, 1, "the string was built as a value");
            self.0.take().expect("argument 1 was read twice")
        }
    }
    let list = Value::List(vec![Value::Int(1)]);
    let mut args = Mixed(Some(list.clone()));
    let (text, rest) = <(&str, Value)>::read_args(&mut args).unwrap();
    assert_eq!((text, rest), ("ţară", list));
}
