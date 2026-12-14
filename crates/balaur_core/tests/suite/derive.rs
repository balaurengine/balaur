//! A derived component: the struct is the schema.

use anyhow::Result;
use balaur_core::app::{App, AppConfig};
use balaur_core::components::derived::{Component, Enum, Fields, Given, Record, Written};
use balaur_core::components::{self};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enum)]
enum Gait {
    Walk,
    #[option(name = "run_fast")]
    Run,
}

#[derive(Debug, PartialEq, Record)]
struct Wave {
    /// How many come
    #[property(default = 3, min = 0)]
    count: i64,
    name: String,
}

/// A thing that walks in waves.
#[derive(Debug, Component)]
#[component(name = "walker")]
struct Walker {
    /// How fast it goes
    #[property(default = 2.5, min = 0.0, unit = "degrees", group = "motion")]
    speed: f32,
    #[property(default = Gait::Walk)]
    gait: Gait,
    /// Its tint
    #[property(color, default = [1.0, 0.5, 0.0, 1.0])]
    tint: [f32; 4],
    #[property(default = "lead")]
    label: String,
    waves: Vec<Wave>,
    /// The gaits it may switch to
    #[property(flags, default = vec![Gait::Walk])]
    may: Vec<Gait>,
    /// Its sprite
    #[property(asset = "texture")]
    sprite: String,
    /// Who it follows
    #[property(node)]
    leader: String,
}

fn app_with_walker() -> App {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.add_component::<Walker>();
    app
}

#[test]
fn the_schema_is_the_fields_in_field_order() {
    let app = app_with_walker();
    let schemas = components::schemas(&app.engine);
    let (_, schema) = schemas.iter().find(|(name, _)| name == "walker").unwrap();
    assert_eq!(
        schema.order(),
        [
            "speed", "gait", "tint", "label", "waves", "may", "sprite", "leader"
        ]
    );
    assert_eq!(schema["may"]["type"].as_str(), Some("flags"));
    assert_eq!(schema["may"]["options"].as_array().map(Vec::len), Some(2));
    assert_eq!(schema["may"]["default"].as_array().map(Vec::len), Some(1));
    assert_eq!(schema["sprite"]["type"].as_str(), Some("asset"));
    assert_eq!(schema["sprite"]["asset"].as_str(), Some("texture"));
    assert_eq!(schema["leader"]["type"].as_str(), Some("node"));
    assert_eq!(schema["speed"]["type"].as_str(), Some("float"));
    assert_eq!(schema["speed"]["default"].as_float(), Some(2.5));
    assert_eq!(schema["speed"]["unit"].as_str(), Some("degrees"));
    assert_eq!(schema["speed"]["group"].as_str(), Some("motion"));
    assert_eq!(
        schema["speed"]["description"].as_str(),
        Some("How fast it goes")
    );
    assert_eq!(schema["gait"]["type"].as_str(), Some("enum"));
    assert_eq!(schema["gait"]["default"].as_str(), Some("walk"));
    assert_eq!(
        schema["gait"]["options"].as_array().unwrap().len(),
        2,
        "{}",
        schema["gait"]
    );
    assert_eq!(schema["tint"]["type"].as_str(), Some("color"));
    assert_eq!(schema["label"]["default"].as_str(), Some("lead"));
    assert_eq!(schema["waves"]["type"].as_str(), Some("list"));
    assert_eq!(schema["waves"]["of"]["type"].as_str(), Some("record"));
    assert_eq!(
        schema["waves"]["of"]["fields"]["count"]["default"].as_integer(),
        Some(3)
    );
}

#[test]
fn a_table_goes_in_and_comes_back_out() {
    let app = app_with_walker();
    let root = app.engine.root();
    let e = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "W", root);
    let asked: toml::Value = toml::from_str(
        r##"speed = 4
gait = "run_fast"
tint = "#ff0000"
waves = [{ count = 5, name = "first" }, { name = "second" }]"##,
    )
    .unwrap();
    components::add(&app.engine, e, "walker", Some(&asked)).unwrap();
    {
        let world = app.engine.world();
        let walker = world.get::<&Walker>(e).unwrap();
        assert!((walker.speed - 4.0).abs() < f32::EPSILON);
        assert_eq!(walker.gait, Gait::Run);
        assert_eq!(
            walker.tint.map(f32::to_bits),
            [1.0f32, 0.0, 0.0, 1.0].map(f32::to_bits)
        );
        assert_eq!(walker.label, "lead");
        assert_eq!(
            walker.waves,
            [
                Wave {
                    count: 5,
                    name: "first".into()
                },
                Wave {
                    count: 3,
                    name: "second".into()
                }
            ]
        );
    }
    let table = components::get(&app.engine, e, "walker").unwrap();
    assert_eq!(table["gait"].as_str(), Some("run_fast"));
    assert_eq!(table["waves"][1]["count"].as_integer(), Some(3));
}

#[test]
fn one_property_is_written_by_its_place_and_a_wrong_shape_is_refused() {
    let mut walker = Walker::default();
    let gait = Walker::NAMES
        .iter()
        .position(|name| *name == "gait")
        .unwrap();
    walker
        .write(gait, (&toml::Value::String("run_fast".into())).into())
        .unwrap();
    assert_eq!(walker.gait, Gait::Run);
    let refused = walker.write(gait, Given::Text("crawl")).unwrap_err();
    assert!(
        format!("{refused:#}").contains("walk, run_fast"),
        "{refused:#}"
    );
    assert_eq!(
        walker.gait,
        Gait::Run,
        "a refused write keeps what was held"
    );
}

/// A level from 0 to 1, refused past 1 by its hook.
#[derive(Debug, Component)]
#[component(name = "dial", after_write = refuse_past_one)]
struct Dial {
    #[property(default = 0.15)]
    level: f32,
    #[property(default = 2)]
    notches: i64,
}

fn refuse_past_one(eng: &balaur_core::Engine, entity: hecs::Entity, _: Written) -> Result<()> {
    let level = eng
        .world()
        .get::<&Dial>(entity)
        .map_or(0.0, |dial| dial.level);
    anyhow::ensure!(level <= 1.0, "a dial goes to 1, not {level}");
    Ok(())
}

fn app_with_dial() -> (App, hecs::Entity) {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.add_component::<Dial>();
    let root = app.engine.root();
    let e = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "D", root);
    (app, e)
}

#[test]
fn a_float_reads_back_as_written_and_a_whole_one_fills_an_int() {
    let (app, e) = app_with_dial();
    let asked: toml::Value = toml::from_str("notches = 7.0").unwrap();
    components::add(&app.engine, e, "dial", Some(&asked)).unwrap();
    let table = components::get(&app.engine, e, "dial").unwrap();
    assert_eq!(table["level"].as_float(), Some(0.15), "not 0.15000000596");
    assert_eq!(table["notches"].as_integer(), Some(7));
    let refused =
        components::set_property(&app.engine, e, "dial", "notches", &toml::Value::Float(2.5));
    assert!(refused.is_err(), "half a notch is not a whole number");
}

#[test]
fn a_whole_set_naming_what_a_component_holds_puts_the_rest_back_at_its_defaults() {
    let (app, e) = app_with_dial();
    let both: toml::Value = toml::from_str("level = 0.5\nnotches = 7").unwrap();
    components::set_whole(&app.engine, e, "dial", Some(&both)).unwrap();
    let level: toml::Value = toml::from_str("level = 0.5").unwrap();
    components::set_whole(&app.engine, e, "dial", Some(&level)).unwrap();
    let table = components::get(&app.engine, e, "dial").unwrap();
    assert_eq!(
        table["level"].as_float(),
        Some(0.5),
        "the control: what it named"
    );
    assert_eq!(table["notches"].as_integer(), Some(2));
}

#[test]
fn a_refused_write_puts_back_what_the_node_held() {
    let (app, e) = app_with_dial();
    let too_far: toml::Value = toml::from_str("level = 3.0").unwrap();
    assert!(components::add(&app.engine, e, "dial", Some(&too_far)).is_err());
    assert!(
        components::get(&app.engine, e, "dial").is_none(),
        "a refused add leaves no component"
    );
    components::add(&app.engine, e, "dial", None).unwrap();
    assert!(
        components::set_property(&app.engine, e, "dial", "level", &toml::Value::Float(3.0))
            .is_err()
    );
    assert_eq!(
        components::property(&app.engine, e, "dial", "level").and_then(|v| v.as_float()),
        Some(0.15),
        "a refused change keeps what was held"
    );
}

#[test]
fn a_property_found_once_is_read_and_written_by_its_place() {
    let (app, e) = app_with_dial();
    components::add(&app.engine, e, "dial", None).unwrap();
    let place = components::place_of(&app.engine, "dial", "notches").unwrap();
    assert!(components::place_of(&app.engine, "dial", "notch").is_none());
    components::set_property_placed(&app.engine, e, &place, Given::Int(9)).unwrap();
    assert_eq!(
        components::property_placed(&app.engine, e, &place).and_then(|v| v.as_integer()),
        Some(9)
    );
    assert_eq!(
        components::property(&app.engine, e, "dial", "notches").and_then(|v| v.as_integer()),
        Some(9),
        "the name and the place reach the one field"
    );
}

/// Each `Walker` property below, written as a script's slots hold it and as a
/// file holds it, and what either leaves there.
fn same_as_a_file(property: &str, given: Given<'_>, file: &str) {
    let app = app_with_walker();
    let root = app.engine.root();
    let (slots, table) = (
        app.engine.spawn_node("Slots", root),
        app.engine.spawn_node("Table", root),
    );
    let place = components::place_of(&app.engine, "walker", property).unwrap();
    let value: toml::Value = toml::from_str(&format!("value = {file}")).unwrap();
    for node in [slots, table] {
        components::add(&app.engine, node, "walker", None).unwrap();
    }
    let by_given = components::set_property_placed(&app.engine, slots, &place, given);
    let by_file = components::set_property(&app.engine, table, "walker", property, &value["value"]);
    assert_eq!(
        by_given.is_ok(),
        by_file.is_ok(),
        "`{property}` from {given:?}: {by_given:?} and {by_file:?}"
    );
    assert_eq!(
        components::get(&app.engine, slots, "walker"),
        components::get(&app.engine, table, "walker"),
        "`{property}` from {given:?}"
    );
}

#[test]
fn a_kind_given_as_it_is_lands_as_a_files_does() {
    same_as_a_file("speed", Given::Float(1.5), "1.5");
    same_as_a_file("speed", Given::Int(2), "2");
    same_as_a_file("gait", Given::Text("run_fast"), "\"run_fast\"");
    same_as_a_file(
        "tint",
        Given::Numbers([0.5, 0.25, 0.75, 0.5], 4),
        "[0.5, 0.25, 0.75, 0.5]",
    );
    same_as_a_file(
        "tint",
        Given::Numbers([0.5, 0.25, 0.75, 0.0], 3),
        "[0.5, 0.25, 0.75]",
    );
    same_as_a_file("tint", Given::Text("#ff0000"), "\"#ff0000\"");
    same_as_a_file("label", Given::Text("led"), "\"led\"");
}

#[test]
fn a_kind_given_as_it_is_refuses_what_a_file_is_refused() {
    same_as_a_file("speed", Given::Text("fast"), "\"fast\"");
    same_as_a_file("speed", Given::Bool(true), "true");
    same_as_a_file("gait", Given::Text("hop"), "\"hop\"");
    same_as_a_file("gait", Given::Int(1), "1");
    same_as_a_file(
        "tint",
        Given::Numbers([0.5, 0.25, 0.0, 0.0], 2),
        "[0.5, 0.25]",
    );
    same_as_a_file("label", Given::Float(1.0), "1.0");
}

#[test]
fn a_property_with_a_form_of_its_own_is_read_with_nothing_built() {
    let app = app_with_walker();
    let node = app.engine.spawn_node("Walker", app.engine.root());
    components::add(&app.engine, node, "walker", None).unwrap();
    let read = |property: &str| {
        let place = components::place_of(&app.engine, "walker", property).unwrap();
        let mut found = None;
        components::given_placed(&app.engine, node, &place, &mut |given| {
            found = Some(format!("{given:?}"));
        });
        found
    };
    assert_eq!(read("speed").as_deref(), Some("Float(2.5)"));
    assert_eq!(read("gait").as_deref(), Some("Text(\"walk\")"));
    assert_eq!(read("label").as_deref(), Some("Text(\"lead\")"));
    assert_eq!(
        read("tint").as_deref(),
        Some("Numbers([1.0, 0.5, 0.0, 1.0], 4)")
    );
    assert_eq!(read("waves"), None, "a list is a value");
}

#[test]
fn a_refused_write_by_its_place_puts_back_what_was_held() {
    let (app, e) = app_with_dial();
    components::add(&app.engine, e, "dial", None).unwrap();
    let place = components::place_of(&app.engine, "dial", "level").unwrap();
    assert!(components::set_property_placed(&app.engine, e, &place, Given::Float(3.0)).is_err());
    assert_eq!(
        components::property(&app.engine, e, "dial", "level").and_then(|v| v.as_float()),
        Some(0.15),
    );
}

#[test]
fn a_write_by_its_place_is_stamped_and_kept() {
    let (app, e) = app_with_dial();
    components::add(&app.engine, e, "dial", None).unwrap();
    let eng = &app.engine;
    let index = components::index_of(eng, "dial").unwrap();
    let place = components::place_of(eng, "dial", "notches").unwrap();
    let since = eng.change_tick();
    eng.advance_change_tick();
    assert!(!components::ticks::changed_since(eng, index, since).contains(&e));
    balaur_core::changes::keep_changes(eng, Some(eng.root()));
    components::set_property_placed(eng, e, &place, Given::Int(4)).unwrap();
    assert!(components::ticks::changed_since(eng, index, since).contains(&e));
    let kept = balaur_core::changes::take_changes(eng);
    assert_eq!(kept.len(), 1);
    assert!(format!("{:?}", kept[0]).contains("notches"), "{kept:?}");
}

/// A knob whose hook keeps what each write said it wrote.
#[derive(Debug, Component)]
#[component(name = "knob", after_write = heard_written)]
struct Knob {
    #[property(default = 0.0)]
    turn: f32,
    #[property(default = 1)]
    clicks: i64,
    #[property(default = "plain")]
    face: String,
    nudge: [f32; 2],
}

thread_local! {
    static HEARD: std::cell::RefCell<Vec<Written>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "the shape a component's `after_write` hook is registered as"
)]
fn heard_written(_: &balaur_core::Engine, _: hecs::Entity, written: Written) -> Result<()> {
    HEARD.with(|heard| heard.borrow_mut().push(written));
    Ok(())
}

fn last_heard() -> Option<Written> {
    HEARD.with(|heard| heard.borrow().last().copied())
}

#[test]
fn a_write_of_two_keys_names_both_and_leaves_the_rest() {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.add_component::<Knob>();
    let root = app.engine.root();
    let e = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "K", root);
    components::add(&app.engine, e, "knob", None).unwrap();

    let two: toml::Value = toml::from_str("turn = 0.5\nface = \"ridged\"").unwrap();
    components::patch(&app.engine, e, "knob", &two).unwrap();
    let Some(Written::Properties(indexes)) = last_heard() else {
        panic!("a two-key write said {:?}", last_heard());
    };
    let names: Vec<&str> = indexes.iter().map(|index| Knob::NAMES[index]).collect();
    assert_eq!(names, ["turn", "face"]);
    let table = components::get(&app.engine, e, "knob").unwrap();
    assert_eq!(table["turn"].as_float(), Some(0.5));
    assert_eq!(table["face"].as_str(), Some("ridged"));
    assert_eq!(
        table["clicks"].as_integer(),
        Some(1),
        "an unwritten key moved"
    );

    let one: toml::Value = toml::from_str("clicks = 4").unwrap();
    components::patch(&app.engine, e, "knob", &one).unwrap();
    assert_eq!(
        last_heard(),
        Some(Written::Property(
            Knob::NAMES.iter().position(|n| *n == "clicks").unwrap()
        ))
    );
}

#[test]
fn a_script_s_patch_of_two_keys_is_one_write_naming_both() {
    use balaur_script::Value;
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.add_component::<Knob>();
    let root = app.engine.root();
    let e = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "K", root);
    components::add(&app.engine, e, "knob", None).unwrap();
    let heard = || HEARD.with(|heard| heard.borrow().len());

    let before = heard();
    let two = Value::Map(vec![
        ("face".into(), Value::Str("ridged".into())),
        ("turn".into(), Value::Num(0.5)),
    ]);
    assert!(balaur_core::node_api::patch_component_of(&app.engine, e, "knob", &two).unwrap());
    assert_eq!(heard(), before + 1, "the hook ran once for the two keys");
    let Some(Written::Properties(indexes)) = last_heard() else {
        panic!("a two-key write said {:?}", last_heard());
    };
    assert_eq!(indexes.iter().count(), 2);
    let table = components::get(&app.engine, e, "knob").unwrap();
    assert_eq!(table["face"].as_str(), Some("ridged"));
    assert_eq!(table["turn"].as_float(), Some(0.5));
}

#[test]
fn a_patch_of_the_vector_a_node_holds_writes_nothing() {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.add_component::<Knob>();
    let root = app.engine.root();
    let e = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "K", root);
    components::add(&app.engine, e, "knob", None).unwrap();
    let heard = || HEARD.with(|heard| heard.borrow().len());

    // 0.1 is no f32, so this is the vector as it reads back widened.
    let same: toml::Value = toml::from_str("nudge = [0.1, 0.2]").unwrap();
    components::patch(&app.engine, e, "knob", &same).unwrap();
    let once = heard();
    components::patch(&app.engine, e, "knob", &same).unwrap();
    components::patch(&app.engine, e, "knob", &same).unwrap();
    assert_eq!(
        heard(),
        once,
        "a repeat of what the node held was written again"
    );

    let moved: toml::Value = toml::from_str("nudge = [0.1, 0.3]").unwrap();
    components::patch(&app.engine, e, "knob", &moved).unwrap();
    assert_eq!(heard(), once + 1, "a vector that moved was not written");
}

#[test]
fn indexes_past_the_last_bit_are_a_whole_write() {
    use balaur_core::components::derived::Indexes;
    assert_eq!(Indexes::written([3]), Written::Property(3));
    assert_eq!(Indexes::written([]), Written::Whole);
    assert_eq!(Indexes::written([1, Indexes::MAX]), Written::Whole);
    let Written::Properties(both) = Indexes::written([Indexes::MAX - 1, 0]) else {
        panic!("two indexes are properties");
    };
    assert_eq!(both.iter().collect::<Vec<_>>(), [0, Indexes::MAX - 1]);
}
