//! Item-Katalog einer Minecraft-Version: ID, Name und Icon-Daten. Blöcke werden mit ihren
//! echten Modellteilen (Quader, Flächen, UV) und der Inventar-Drehung des Modells geliefert,
//! damit die Oberfläche sie wie im Spiel zeichnen kann – auch Ambosse, Treppen oder Zäune.

use super::{asset_language, client_jar, json_string_map, open_zip, read_zip_bytes, read_zip_json, strip_namespace, valid_language};
use base64::{engine::general_purpose, Engine as _};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;

const FACE_NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ItemIcon {
    /// Flaches Item-Bild, optional mit zweiter Ebene (Trank-Flasche, Lederrüstung)
    Flat {
        texture: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        overlay: Option<String>,
    },
    /// Blockmodell aus Quadern
    Model {
        elements: Vec<ModelElement>,
        gui: GuiTransform,
    },
    None,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct GuiTransform {
    pub rotation: [f32; 3],
    pub translation: [f32; 3],
    pub scale: [f32; 3],
}

impl Default for GuiTransform {
    /// Wie `block/block`: leicht von oben, um 225° gedreht
    fn default() -> Self {
        Self {
            rotation: [30.0, 225.0, 0.0],
            translation: [0.0; 3],
            scale: [0.625; 3],
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ModelElement {
    pub from: [f32; 3],
    pub to: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<ElementRotation>,
    pub faces: BTreeMap<String, ModelFace>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ElementRotation {
    pub origin: [f32; 3],
    pub axis: String,
    pub angle: f32,
    pub rescale: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ModelFace {
    pub texture: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uv: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "is_zero")]
    pub rotation: i32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tint: bool,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

#[derive(Serialize, Clone)]
pub struct CatalogItem {
    pub id: String,
    pub name: String,
    pub english: String,
    pub icon: ItemIcon,
}

/// Katalog je (JAR, Sprache)
static CATALOG: Mutex<Option<HashMap<String, Vec<CatalogItem>>>> = Mutex::new(None);

/// Erstes referenziertes Modell in einer Item-Definition (`items/<id>.json`).
/// Spezial-Modelle (Banner, Köpfe, Truhen, Schilde) zeichnet das Spiel per Code –
/// ihre Basis-Modelle haben kein brauchbares Bild und werden übersprungen.
fn first_model_ref(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Object(obj) => {
            if obj.get("type").and_then(|t| t.as_str()) == Some("minecraft:special") {
                return None;
            }
            if let Some(model) = obj.get("model").and_then(|m| m.as_str()) {
                return Some(model.to_string());
            }
            obj.values().find_map(first_model_ref)
        }
        serde_json::Value::Array(items) => items.iter().find_map(first_model_ref),
        _ => None,
    }
}

fn vec3(value: &serde_json::Value) -> Option<[f32; 3]> {
    let list = value.as_array()?;
    if list.len() != 3 {
        return None;
    }
    Some([
        list[0].as_f64()? as f32,
        list[1].as_f64()? as f32,
        list[2].as_f64()? as f32,
    ])
}

fn vec4(value: &serde_json::Value) -> Option<[f32; 4]> {
    let list = value.as_array()?;
    if list.len() != 4 {
        return None;
    }
    Some([
        list[0].as_f64()? as f32,
        list[1].as_f64()? as f32,
        list[2].as_f64()? as f32,
        list[3].as_f64()? as f32,
    ])
}

fn gui_transform(value: &serde_json::Value) -> GuiTransform {
    let default = GuiTransform::default();
    GuiTransform {
        rotation: vec3(&value["rotation"]).unwrap_or([0.0; 3]),
        translation: vec3(&value["translation"]).unwrap_or(default.translation),
        scale: vec3(&value["scale"]).unwrap_or([1.0; 3]),
    }
}

/// Bestimmt das Icon eines Modells: Eltern-Kette ablaufen, Texturvariablen auflösen.
pub(crate) fn resolve_icon(
    model_ref: &str,
    load_model: &mut dyn FnMut(&str) -> Option<serde_json::Value>,
) -> ItemIcon {
    let mut textures: HashMap<String, String> = HashMap::new();
    let mut chain: Vec<String> = Vec::new();
    let mut elements: Option<serde_json::Value> = None;
    let mut gui: Option<GuiTransform> = None;
    let mut current = Some(strip_namespace(model_ref).to_string());
    while let Some(path) = current.take() {
        if chain.len() >= 12 || chain.contains(&path) {
            break;
        }
        chain.push(path.clone());
        let Some(model) = load_model(&path) else {
            break;
        };
        if let Some(obj) = model["textures"].as_object() {
            for (key, value) in obj {
                // Neuere Versionen: {"sprite": "...", "force_translucent": true}
                if let Some(value) = value.as_str().or_else(|| value["sprite"].as_str()) {
                    // Das Kind-Modell gewinnt gegen seine Eltern
                    textures.entry(key.clone()).or_insert_with(|| value.to_string());
                }
            }
        }
        if elements.is_none() && model["elements"].is_array() {
            elements = Some(model["elements"].clone());
        }
        if gui.is_none() && model["display"]["gui"].is_object() {
            gui = Some(gui_transform(&model["display"]["gui"]));
        }
        current = model["parent"].as_str().map(|p| strip_namespace(p).to_string());
    }

    // Vor 1.21.4: per Code gezeichnete Items (Banner, Köpfe, Truhen, Schilde)
    if chain.iter().any(|p| p == "builtin/entity") {
        return ItemIcon::None;
    }

    let resolve = |key: &str| -> Option<String> {
        let mut value = textures.get(key.trim_start_matches('#'))?;
        for _ in 0..8 {
            match value.strip_prefix('#') {
                Some(reference) => value = textures.get(reference)?,
                None => break,
            }
        }
        let path = strip_namespace(value);
        (!path.starts_with('#') && path.contains('/')).then(|| path.to_string())
    };

    let flat = chain
        .iter()
        .any(|p| p == "item/generated" || p.starts_with("item/handheld") || p == "builtin/generated");
    if flat || (elements.is_none() && textures.contains_key("layer0")) {
        if let Some(texture) = resolve("layer0") {
            return ItemIcon::Flat {
                texture,
                overlay: resolve("layer1"),
            };
        }
    }

    let Some(serde_json::Value::Array(raw_elements)) = elements else {
        return ItemIcon::None;
    };
    let mut parsed = Vec::new();
    for element in &raw_elements {
        let (Some(from), Some(to)) = (vec3(&element["from"]), vec3(&element["to"])) else {
            continue;
        };
        let mut faces = BTreeMap::new();
        for name in FACE_NAMES {
            let face = &element["faces"][name];
            let Some(texture) = face["texture"].as_str().and_then(resolve) else {
                continue;
            };
            faces.insert(
                name.to_string(),
                ModelFace {
                    texture,
                    uv: vec4(&face["uv"]),
                    rotation: face["rotation"].as_i64().unwrap_or(0) as i32,
                    tint: face.get("tintindex").is_some_and(|t| !t.is_null()),
                },
            );
        }
        if faces.is_empty() {
            continue;
        }
        let rotation = element["rotation"].as_object().and_then(|r| {
            Some(ElementRotation {
                origin: vec3(r.get("origin")?).unwrap_or([8.0; 3]),
                axis: r.get("axis")?.as_str()?.to_string(),
                angle: r.get("angle")?.as_f64()? as f32,
                rescale: r.get("rescale").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        });
        parsed.push(ModelElement { from, to, rotation, faces });
    }
    if parsed.is_empty() {
        return ItemIcon::None;
    }
    ItemIcon::Model {
        elements: parsed,
        gui: gui.unwrap_or_default(),
    }
}

fn title_case(id: &str) -> String {
    id.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_catalog(jar: &Path, translations: &HashMap<String, String>) -> Result<Vec<CatalogItem>, String> {
    let mut zip = open_zip(jar)?;
    let english = json_string_map(read_zip_json(&mut zip, "assets/minecraft/lang/en_us.json"));

    // Ab 1.21.4 gibt es pro Item eine Definition unter items/, davor nur Item-Modelle
    let names: Vec<String> = zip.file_names().map(str::to_string).collect();
    let mut ids: Vec<(String, bool)> = names
        .iter()
        .filter_map(|n| n.strip_prefix("assets/minecraft/items/")?.strip_suffix(".json"))
        .map(|id| (id.to_string(), true))
        .collect();
    if ids.is_empty() {
        ids = names
            .iter()
            .filter_map(|n| n.strip_prefix("assets/minecraft/models/item/")?.strip_suffix(".json"))
            .filter(|id| {
                english.contains_key(&format!("item.minecraft.{id}"))
                    || english.contains_key(&format!("block.minecraft.{id}"))
            })
            .map(|id| (id.to_string(), false))
            .collect();
    }

    let mut models: HashMap<String, Option<serde_json::Value>> = HashMap::new();
    let mut items = Vec::with_capacity(ids.len());
    for (id, has_definition) in ids {
        if id == "air" || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
            continue;
        }
        let model_ref = if has_definition {
            read_zip_json(&mut zip, &format!("assets/minecraft/items/{id}.json"))
                .and_then(|definition| first_model_ref(&definition["model"]))
        } else {
            Some(format!("item/{id}"))
        };
        let icon = match model_ref {
            Some(model_ref) => resolve_icon(&model_ref, &mut |path: &str| {
                models
                    .entry(path.to_string())
                    .or_insert_with(|| read_zip_json(&mut zip, &format!("assets/minecraft/models/{path}.json")))
                    .clone()
            }),
            None => ItemIcon::None,
        };
        let keys = [format!("item.minecraft.{id}"), format!("block.minecraft.{id}")];
        let english_name = keys
            .iter()
            .find_map(|k| english.get(k))
            .cloned()
            .unwrap_or_else(|| title_case(&id));
        let name = keys
            .iter()
            .find_map(|k| translations.get(k))
            .cloned()
            .unwrap_or_else(|| english_name.clone());
        items.push(CatalogItem {
            id,
            name,
            english: english_name,
            icon,
        });
    }
    items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(items)
}

/// Alle Items einer Version (ohne Version: neueste vorhandene) mit Namen in `language`
/// (z. B. `de_de`) und Icon-Daten.
#[tauri::command]
pub async fn mcutils_item_catalog(language: String, version: Option<String>) -> Result<Vec<CatalogItem>, String> {
    let language = if valid_language(&language) { language } else { "en_us".to_string() };
    let jar = client_jar(version.as_deref()).await?;
    let key = format!("{}|{}", jar.display(), language);
    if let Some(items) = CATALOG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|cache| cache.get(&key))
    {
        return Ok(items.clone());
    }

    let lang = language.clone();
    let items = tokio::task::spawn_blocking(move || build_catalog(&jar, &asset_language(&lang)))
        .await
        .map_err(|e| e.to_string())??;

    CATALOG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key, items.clone());
    Ok(items)
}

// ── Texturen einer Version ──────────────────────────────────────────────────

/// Bereits gelesene Texturen: "JAR|Pfad" → Data-URL
static TEXTURES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

const MAX_TEXTURE_PATHS: usize = 400;

/// Erlaubt nur Pfade wie `block/grass_block_top` oder `entity/banner/base`.
pub(crate) fn valid_texture_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 120
        && !path.contains("..")
        && !path.starts_with('/')
        && path
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_/-.".contains(c))
}

/// Texturen einer Version (ohne Version: neueste vorhandene) als Data-URLs.
/// Fehlende Pfade werden weggelassen.
#[tauri::command]
pub async fn mcutils_textures(version: Option<String>, paths: Vec<String>) -> Result<HashMap<String, String>, String> {
    let jar = client_jar(version.as_deref()).await?;
    let prefix = format!("{}|", jar.display());
    let paths: Vec<String> = paths
        .into_iter()
        .filter(|p| valid_texture_path(p))
        .take(MAX_TEXTURE_PATHS)
        .collect();

    let mut result = HashMap::new();
    let missing: Vec<String> = {
        let cache = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
        paths
            .into_iter()
            .filter(|p| match cache.as_ref().and_then(|c| c.get(&format!("{prefix}{p}"))) {
                Some(url) => {
                    result.insert(p.clone(), url.clone());
                    false
                }
                None => true,
            })
            .collect()
    };
    if missing.is_empty() {
        return Ok(result);
    }

    let found = tokio::task::spawn_blocking(move || -> Result<HashMap<String, String>, String> {
        let mut zip = open_zip(&jar)?;
        Ok(missing
            .into_iter()
            .filter_map(|path| {
                let bytes = read_zip_bytes(&mut zip, &format!("assets/minecraft/textures/{path}.png"))?;
                Some((path, format!("data:image/png;base64,{}", general_purpose::STANDARD.encode(bytes))))
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())??;

    let mut cache = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    for (path, url) in found {
        cache.insert(format!("{prefix}{path}"), url.clone());
        result.insert(path, url);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn models() -> HashMap<String, serde_json::Value> {
        HashMap::from([
            ("item/diamond_sword".into(), json!({"parent": "minecraft:item/handheld", "textures": {"layer0": "minecraft:item/diamond_sword"}})),
            ("item/handheld".into(), json!({"parent": "item/generated"})),
            ("block/block".into(), json!({"display": {"gui": {"rotation": [30, 225, 0], "translation": [0, 0, 0], "scale": [0.625, 0.625, 0.625]}}})),
            ("block/cube".into(), json!({"parent": "block/block", "elements": [{"from": [0, 0, 0], "to": [16, 16, 16], "faces": {
                "up": {"texture": "#up"}, "north": {"texture": "#north"}, "east": {"texture": "#east"}, "down": {"texture": "#down"}}}]})),
            ("block/cube_column".into(), json!({"parent": "block/cube", "textures": {"particle": "#side", "up": "#end", "down": "#end", "north": "#side", "east": "#side"}})),
            ("block/oak_log".into(), json!({"parent": "minecraft:block/cube_column", "textures": {"end": "minecraft:block/oak_log_top", "side": "minecraft:block/oak_log"}})),
            ("block/glass".into(), json!({"parent": "minecraft:block/cube_column", "textures": {"end": {"sprite": "minecraft:block/glass"}, "side": {"sprite": "minecraft:block/glass"}}})),
            ("block/stairs".into(), json!({"parent": "block/block", "display": {"gui": {"rotation": [30, 135, 0], "scale": [0.625, 0.625, 0.625]}},
                "elements": [{"from": [0, 0, 0], "to": [16, 8, 16], "faces": {"up": {"texture": "#top", "tintindex": 0}}},
                             {"from": [8, 8, 0], "to": [16, 16, 16], "rotation": {"origin": [8, 8, 8], "axis": "y", "angle": 22.5}, "faces": {"up": {"texture": "#top", "uv": [8, 0, 16, 16], "rotation": 90}}}]})),
            ("block/oak_stairs".into(), json!({"parent": "minecraft:block/stairs", "textures": {"top": "minecraft:block/oak_planks"}})),
        ])
    }

    fn icon(model: &str) -> ItemIcon {
        let models = models();
        resolve_icon(model, &mut |path: &str| models.get(path).cloned())
    }

    #[test]
    fn flat_items_use_their_layers() {
        assert_eq!(
            icon("minecraft:item/diamond_sword"),
            ItemIcon::Flat { texture: "item/diamond_sword".into(), overlay: None }
        );
    }

    #[test]
    fn block_models_keep_elements_textures_and_gui_rotation() {
        let ItemIcon::Model { elements, gui } = icon("minecraft:block/oak_log") else {
            panic!("kein Modell");
        };
        assert_eq!(gui.rotation, [30.0, 225.0, 0.0]);
        assert_eq!(elements.len(), 1);
        assert_eq!(elements[0].faces["up"].texture, "block/oak_log_top");
        assert_eq!(elements[0].faces["north"].texture, "block/oak_log");

        // Neue Texturschreibweise {"sprite": …}
        let ItemIcon::Model { elements, .. } = icon("minecraft:block/glass") else {
            panic!("kein Modell");
        };
        assert_eq!(elements[0].faces["east"].texture, "block/glass");

        // Treppen: eigene GUI-Drehung, zwei Quader, UV/Drehung/Färbung bleiben erhalten
        let ItemIcon::Model { elements, gui } = icon("minecraft:block/oak_stairs") else {
            panic!("kein Modell");
        };
        assert_eq!(gui.rotation, [30.0, 135.0, 0.0]);
        assert_eq!(elements.len(), 2);
        assert!(elements[0].faces["up"].tint);
        assert_eq!(elements[1].faces["up"].uv, Some([8.0, 0.0, 16.0, 16.0]));
        assert_eq!(elements[1].faces["up"].rotation, 90);
        assert_eq!(elements[1].rotation.as_ref().map(|r| r.angle), Some(22.5));
    }

    #[test]
    fn unknown_models_have_no_icon() {
        assert_eq!(icon("minecraft:block/unknown"), ItemIcon::None);
    }

    #[test]
    fn finds_model_in_nested_item_definitions() {
        let definition = json!({"type": "minecraft:condition", "on_false": {"type": "minecraft:model", "model": "minecraft:item/compass_16"}});
        assert_eq!(first_model_ref(&definition).as_deref(), Some("minecraft:item/compass_16"));
        let special = json!({"type": "minecraft:special", "base": "minecraft:item/template_banner", "model": {"type": "minecraft:banner"}});
        assert_eq!(first_model_ref(&special), None);
    }

    #[test]
    fn texture_paths_are_restricted() {
        assert!(valid_texture_path("block/oak_log_top"));
        assert!(valid_texture_path("entity/banner/base"));
        assert!(!valid_texture_path("../secret"));
        assert!(!valid_texture_path("/etc/passwd"));
        assert_eq!(title_case("music_disc_cat"), "Music Disc Cat");
    }
}
