# Plan: editor tools

The editor tools still to build. Each is a workspace tool or a dock registered
like the built-ins, and each lands with a `--state` self-test.

## Steps

1. **Drop an asset on a node or a property.** A card dragged out of the Assets
   dock lands only in the viewport (`dock::drop_card` in
   `editor/scripts/dock.bs`, through `dropin::place_file`). Let a tree row take
   it as a child or a component, and an inspector property that names an asset
   take its path. Done when both drops go through history and a self-test
   makes each.
