//! What a shelf holds. The game draws a `*_shelf` block's three items with a
//! block-entity renderer, so the jar's shelf model is the empty shelf. The
//! editor writes a shelf's block-entity items into the scene as a
//! render-only `items=white_banner+air+book` state ([`items_state`], slot 0
//! first), which never goes to the server, and the renderers draw each item
//! as a flat element standing in its slot ([`item_elements`]): a banner as a
//! small flag in its colour, any other item as its inventory sprite.

use serde_json::{json, Value};

/// Whether `id` (namespace optional) is a shelf block, not a bookshelf.
pub fn is_shelf(id: &str) -> bool {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    id.ends_with("_shelf") && !id.ends_with("bookshelf")
}

/// The `items` state value for a shelf's block-entity SNBT
/// (`{Items:[{Slot:0b,id:"minecraft:white_banner",Count:1b}]}`): the three
/// slots joined by `+`, `air` where a slot is empty, namespaces dropped.
/// `None` when it holds nothing.
pub fn items_state(data: &str) -> Option<String> {
    let mut slots = [String::from("air"), String::from("air"), String::from("air")];
    let mut any = false;
    let Some(start) = data.find("Items") else { return None };
    for entry in data[start..].split('{').skip(1) {
        let value = |key: &str| -> Option<&str> {
            let i = entry.find(&format!("{key}:"))? + key.len() + 1;
            let v = entry[i..].trim_start();
            Some(v.split([',', '}']).next()?.trim().trim_matches(['"', '\'']))
        };
        let (Some(slot), Some(id)) = (value("Slot"), value("id")) else { continue };
        let Ok(slot) = slot.trim_end_matches(['b', 'B']).parse::<usize>() else { continue };
        if slot < 3 && !id.is_empty() {
            slots[slot] = id.strip_prefix("minecraft:").unwrap_or(id).to_string();
            any = true;
        }
    }
    any.then(|| slots.join("+"))
}

/// Block-model elements for a shelf's `items` state, in the north-facing
/// shelf's own frame (open to the north, back panel at z 13..16): one thin
/// plate per filled slot, standing just in front of the back panel and
/// showing its north face. `has` says which textures the jar holds; an item
/// with neither a banner colour nor a sprite is left out.
pub(super) fn item_elements(items: &str, has: &dyn Fn(&str) -> bool) -> Vec<Value> {
    let mut out = Vec::new();
    for (slot, item) in items.split('+').take(3).enumerate() {
        if item == "air" || item.is_empty() {
            continue;
        }
        // Slot centres a third of the block apart, as the game spaces them.
        // The game's slot 0 is on the shelf's left as you face it, which is
        // east in the north-facing frame.
        let cx = 13.0 - 5.0 * slot as f32;
        let (tex, w, y0, y1, uv) = if let Some(colour) = super::banner::banner_colour(item) {
            // A banner item: a flag, taller than wide, in its base colour.
            (format!("block/{colour}_wool"), 4.0, 5.0, 11.0, [0.0, 0.0, 4.0, 6.0])
        } else if has(&format!("item/{item}")) {
            (format!("item/{item}"), 4.0, 6.0, 10.0, [0.0, 0.0, 16.0, 16.0])
        } else {
            continue;
        };
        out.push(json!({
            "from": [cx - w / 2.0, y0, 12.4],
            "to": [cx + w / 2.0, y1, 12.5],
            "faces": { "north": { "uv": uv, "texture": tex } }
        }));
    }
    out
}
