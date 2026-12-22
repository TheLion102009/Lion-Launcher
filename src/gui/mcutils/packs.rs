//! Resource Packs: selbst gezeichnete Texturen als Pack installieren bzw. exportieren und
//! vorhandene Packs auf eine andere Minecraft-Version umstellen.
//!
//! Das Pack-Format kommt aus der `version.json` im Client-JAR der Zielversion; nur wenn es dort
//! fehlt, hilft eine Tabelle. Ab Format 65 (1.21.9) schreibt `pack.mcmeta` `min_format`/
//! `max_format`, davor `pack_format`.

use super::catalog::valid_texture_path;
use super::{client_jar, decode_base64, load_profile, open_zip, read_zip_bytes, read_zip_json, save_dialog};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackFormat {
    pub major: u32,
    pub minor: u32,
}

/// Ab diesem Format ersetzen `min_format`/`max_format` das alte `pack_format` (1.21.9).
const RANGE_FORMAT_SINCE: u32 = 65;

fn format_from_version_json(value: &serde_json::Value) -> Option<PackFormat> {
    let pack = &value["pack_version"];
    if let Some(major) = pack["resource_major"].as_u64() {
        return Some(PackFormat { major: major as u32, minor: pack["resource_minor"].as_u64().unwrap_or(0) as u32 });
    }
    if let Some(major) = pack["resource"].as_u64() {
        return Some(PackFormat { major: major as u32, minor: 0 });
    }
    // 1.14 – 1.15: nur eine Zahl
    pack.as_u64().map(|major| PackFormat { major: major as u32, minor: 0 })
}

/// Bekannte Formate für Versionen, deren JAR keine Angabe enthält (vor 1.14).
fn format_from_table(version: &str) -> Option<PackFormat> {
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let (minor, patch) = match parts.as_slice() {
        [1, minor] => (*minor, 0),
        [1, minor, patch] => (*minor, *patch),
        _ => return None,
    };
    let major = match (minor, patch) {
        (6..=8, _) => 1,
        (9..=10, _) => 2,
        (11..=12, _) => 3,
        (13..=14, _) => 4,
        (15, _) | (16, 0..=1) => 5,
        (16, _) => 6,
        (17, _) => 7,
        (18, _) => 8,
        (19, 0..=2) => 9,
        (19, 3) => 12,
        (19, _) => 13,
        (20, 0..=1) => 15,
        (20, 2) => 18,
        (20, 3..=4) => 22,
        (20, _) => 32,
        (21, 0..=1) => 34,
        (21, 2..=3) => 42,
        (21, 4) => 46,
        (21, 5) => 55,
        (21, 6) => 63,
        (21, 7..=8) => 64,
        _ => return None,
    };
    Some(PackFormat { major, minor: 0 })
}

/// Pack-Format einer Version (aus dem Client-JAR, sonst aus der Tabelle).
fn pack_format(jar: &Path, version: &str) -> Result<PackFormat, String> {
    open_zip(jar)
        .ok()
        .and_then(|mut zip| read_zip_json(&mut zip, "version.json"))
        .and_then(|value| format_from_version_json(&value))
        .or_else(|| format_from_table(version))
        .ok_or_else(|| format!("Das Resource-Pack-Format von Minecraft {version} ist unbekannt"))
}

/// Setzt die Format-Angaben in einem `pack`-Abschnitt passend zur Zielversion.
fn set_pack_format(pack: &mut serde_json::Map<String, serde_json::Value>, format: PackFormat) {
    for key in ["pack_format", "supported_formats", "min_format", "max_format"] {
        pack.remove(key);
    }
    if format.major >= RANGE_FORMAT_SINCE {
        pack.insert("min_format".into(), serde_json::json!([format.major, format.minor]));
        pack.insert("max_format".into(), serde_json::json!(format.major));
    } else {
        pack.insert("pack_format".into(), serde_json::json!(format.major));
    }
}

fn pack_mcmeta(description: &str, format: PackFormat) -> Vec<u8> {
    let mut pack = serde_json::Map::new();
    pack.insert("description".into(), serde_json::Value::String(description.to_string()));
    set_pack_format(&mut pack, format);
    serde_json::to_vec_pretty(&serde_json::json!({ "pack": pack })).unwrap_or_default()
}

/// Dateiname für ein Pack (ohne Pfadtrenner und Sonderzeichen).
fn safe_pack_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_.()+".contains(c) { c } else { '_' })
        .take(64)
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "Lion-Pack".to_string()
    } else {
        cleaned
    }
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn zip_options() -> zip::write::FileOptions {
    zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("lion-tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("Pack konnte nicht geschrieben werden: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("Pack konnte nicht geschrieben werden: {e}"))
}

/// Trägt ein Pack in die `options.txt` eines Profils ein (oberste Priorität).
/// Gibt zurück, ob die Datei geändert wurde.
fn enable_in_options(game_dir: &Path, file_name: &str, format: PackFormat) -> Result<bool, String> {
    // Vor 1.13 standen Packs ohne "file/"-Präfix in der Liste
    let entry = if format.major <= 3 { file_name.to_string() } else { format!("file/{file_name}") };
    let path = game_dir.join("options.txt");
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    let mut found = false;
    let mut changed = false;
    let mut lines: Vec<String> = content
        .lines()
        .map(|line| {
            let Some(value) = line.strip_prefix("resourcePacks:") else {
                if let Some(value) = line.strip_prefix("incompatibleResourcePacks:") {
                    // Ein neu geschriebenes Pack ist kompatibel – alte Markierung entfernen
                    let mut list: Vec<String> = serde_json::from_str(value).unwrap_or_default();
                    let before = list.len();
                    list.retain(|p| p != &entry);
                    if list.len() != before {
                        changed = true;
                        return format!("incompatibleResourcePacks:{}", serde_json::to_string(&list).unwrap_or_default());
                    }
                }
                return line.to_string();
            };
            found = true;
            let mut list: Vec<String> = serde_json::from_str(value).unwrap_or_default();
            if list.contains(&entry) {
                return line.to_string();
            }
            if format.major > 3 && !list.iter().any(|p| p == "vanilla") {
                list.insert(0, "vanilla".to_string());
            }
            list.push(entry.clone());
            changed = true;
            format!("resourcePacks:{}", serde_json::to_string(&list).unwrap_or_default())
        })
        .collect();
    if !found {
        let list = if format.major > 3 { vec!["vanilla".to_string(), entry] } else { vec![entry] };
        lines.push(format!("resourcePacks:{}", serde_json::to_string(&list).unwrap_or_default()));
        changed = true;
    }
    if changed {
        let mut text = lines.join("\n");
        text.push('\n');
        std::fs::write(&path, text).map_err(|e| format!("options.txt konnte nicht geändert werden: {e}"))?;
    }
    Ok(changed)
}

// ── Resource-Pack-Creator ───────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct PackTexture {
    /// Textur-Pfad wie `block/stone` oder `item/diamond_sword`
    path: String,
    /// PNG als Base64 oder Data-URL
    png: String,
}

#[derive(Deserialize)]
pub struct PackSpec {
    name: String,
    #[serde(default)]
    description: String,
    /// pack.png (64×64) als Data-URL
    icon: Option<String>,
    textures: Vec<PackTexture>,
}

#[derive(Serialize)]
pub struct PackTarget {
    pub version: String,
    pub format: PackFormat,
}

#[derive(Serialize)]
pub struct InstalledPack {
    pub path: String,
    pub file_name: String,
    pub format: PackFormat,
    pub activated: bool,
}

/// Baut das ZIP eines selbst gezeichneten Packs. Animationsdaten (`.png.mcmeta`) der
/// Originaltexturen werden aus dem JAR übernommen, sonst wären animierte Texturen verzerrt.
fn build_creator_pack(spec: &PackSpec, format: PackFormat, jar: &Path) -> Result<Vec<u8>, String> {
    if spec.textures.is_empty() {
        return Err("Das Pack enthält noch keine Texturen".to_string());
    }
    let mut source = open_zip(jar).ok();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let description = if spec.description.trim().is_empty() { "Erstellt mit dem Lion Launcher" } else { spec.description.trim() };
    writer.start_file("pack.mcmeta", zip_options()).map_err(|e| e.to_string())?;
    writer.write_all(&pack_mcmeta(description, format)).map_err(|e| e.to_string())?;

    if let Some(icon) = spec.icon.as_deref().map(decode_base64).transpose()? {
        if is_png(&icon) {
            writer.start_file("pack.png", zip_options()).map_err(|e| e.to_string())?;
            writer.write_all(&icon).map_err(|e| e.to_string())?;
        }
    }

    let mut written = HashSet::new();
    for texture in &spec.textures {
        if !valid_texture_path(&texture.path) {
            return Err(format!("Ungültiger Textur-Pfad: {}", texture.path));
        }
        if !written.insert(texture.path.clone()) {
            continue;
        }
        let png = decode_base64(&texture.png)?;
        if !is_png(&png) {
            return Err(format!("{} ist kein PNG", texture.path));
        }
        let base = format!("assets/minecraft/textures/{}.png", texture.path);
        writer.start_file(base.as_str(), zip_options()).map_err(|e| e.to_string())?;
        writer.write_all(&png).map_err(|e| e.to_string())?;
        let meta_name = format!("{base}.mcmeta");
        if let Some(meta) = source.as_mut().and_then(|zip| read_zip_bytes(zip, &meta_name)) {
            writer.start_file(meta_name.as_str(), zip_options()).map_err(|e| e.to_string())?;
            writer.write_all(&meta).map_err(|e| e.to_string())?;
        }
    }
    Ok(writer.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Version und Pack-Format eines Profils (für die Anzeige im Creator).
#[tauri::command]
pub async fn mcutils_pack_target(profile_id: String) -> Result<PackTarget, String> {
    let profile = load_profile(&profile_id).await?;
    let version = profile.minecraft_version.clone();
    let jar = client_jar(Some(&version)).await?;
    let format = tokio::task::spawn_blocking({
        let version = version.clone();
        move || pack_format(&jar, &version)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(PackTarget { version, format })
}

fn ensure_java_profile(profile: &crate::types::profile::Profile) -> Result<(), String> {
    if profile.loader.loader == crate::types::version::ModLoader::Horizon {
        return Err("Horizon-Profile unterstützen keine Java-Resource-Packs".to_string());
    }
    Ok(())
}

/// Installiert ein selbst gezeichnetes Pack in den `resourcepacks`-Ordner eines Profils.
#[tauri::command]
pub async fn mcutils_install_pack(profile_id: String, pack: PackSpec, activate: bool) -> Result<InstalledPack, String> {
    let profile = load_profile(&profile_id).await?;
    ensure_java_profile(&profile)?;
    let version = profile.minecraft_version.clone();
    let jar = client_jar(Some(&version)).await?;
    let game_dir = profile.game_dir.clone();
    tokio::task::spawn_blocking(move || {
        let format = pack_format(&jar, &version)?;
        let bytes = build_creator_pack(&pack, format, &jar)?;
        let file_name = format!("{}.zip", safe_pack_name(&pack.name));
        let path = game_dir.join("resourcepacks").join(&file_name);
        write_atomic(&path, &bytes)?;
        let activated = activate && enable_in_options(&game_dir, &file_name, format)?;
        Ok(InstalledPack { path: path.to_string_lossy().to_string(), file_name, format, activated })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Exportiert ein selbst gezeichnetes Pack für eine Version als ZIP (Speichern-Dialog).
#[tauri::command]
pub async fn mcutils_export_pack(version: String, pack: PackSpec) -> Result<Option<String>, String> {
    let jar = client_jar(Some(&version)).await?;
    let file_name = format!("{}.zip", safe_pack_name(&pack.name));
    let bytes = tokio::task::spawn_blocking(move || {
        let format = pack_format(&jar, &version)?;
        build_creator_pack(&pack, format, &jar)
    })
    .await
    .map_err(|e| e.to_string())??;
    let Some(path) = save_dialog(file_name).await? else {
        return Ok(None);
    };
    std::fs::write(&path, bytes).map_err(|e| format!("Pack konnte nicht gespeichert werden: {e}"))?;
    Ok(Some(path.to_string_lossy().to_string()))
}

// ── Pack-Konverter ──────────────────────────────────────────────────────────

/// Texturen, die mit 1.13 (Format 4) umbenannt wurden: (alt, neu) relativ zu blocks/ bzw. block/.
fn flattening_block_renames() -> Vec<(String, String)> {
    let mut renames: Vec<(String, String)> = [
        ("anvil_base", "anvil"), ("anvil_top_damaged_0", "anvil_top"), ("anvil_top_damaged_1", "chipped_anvil_top"),
        ("anvil_top_damaged_2", "damaged_anvil_top"), ("brick", "bricks"), ("cobblestone_mossy", "mossy_cobblestone"),
        ("stonebrick", "stone_bricks"), ("stonebrick_mossy", "mossy_stone_bricks"), ("stonebrick_cracked", "cracked_stone_bricks"),
        ("stonebrick_carved", "chiseled_stone_bricks"), ("stone_andesite", "andesite"), ("stone_andesite_smooth", "polished_andesite"),
        ("stone_diorite", "diorite"), ("stone_diorite_smooth", "polished_diorite"), ("stone_granite", "granite"),
        ("stone_granite_smooth", "polished_granite"), ("grass_side", "grass_block_side"), ("grass_top", "grass_block_top"),
        ("grass_side_overlay", "grass_block_side_overlay"), ("grass_side_snowed", "grass_block_snow"), ("dirt_podzol_side", "podzol_side"),
        ("dirt_podzol_top", "podzol_top"), ("tallgrass", "grass"), ("deadbush", "dead_bush"), ("reeds", "sugar_cane"),
        ("waterlily", "lily_pad"), ("web", "cobweb"), ("mushroom_brown", "brown_mushroom"), ("mushroom_red", "red_mushroom"),
        ("mushroom_block_skin_brown", "brown_mushroom_block"), ("mushroom_block_skin_red", "red_mushroom_block"),
        ("mushroom_block_skin_stem", "mushroom_stem"), ("flower_dandelion", "dandelion"), ("flower_rose", "poppy"),
        ("flower_blue_orchid", "blue_orchid"), ("flower_allium", "allium"), ("flower_houstonia", "azure_bluet"),
        ("flower_tulip_red", "red_tulip"), ("flower_tulip_orange", "orange_tulip"), ("flower_tulip_white", "white_tulip"),
        ("flower_tulip_pink", "pink_tulip"), ("flower_oxeye_daisy", "oxeye_daisy"), ("hardened_clay", "terracotta"),
        ("sandstone_normal", "sandstone"), ("sandstone_carved", "chiseled_sandstone"), ("sandstone_smooth", "cut_sandstone"),
        ("red_sandstone_normal", "red_sandstone"), ("red_sandstone_carved", "chiseled_red_sandstone"),
        ("red_sandstone_smooth", "cut_red_sandstone"), ("quartz_block_chiseled", "chiseled_quartz_block"),
        ("quartz_block_chiseled_top", "chiseled_quartz_block_top"), ("quartz_block_lines", "quartz_pillar"),
        ("quartz_block_lines_top", "quartz_pillar_top"), ("quartz_ore", "nether_quartz_ore"), ("nether_brick", "nether_bricks"),
        ("red_nether_brick", "red_nether_bricks"), ("prismarine_rough", "prismarine"), ("prismarine_dark", "dark_prismarine"),
        ("sponge_wet", "wet_sponge"), ("ice_packed", "packed_ice"), ("noteblock", "note_block"), ("furnace_front_off", "furnace_front"),
        ("dispenser_front_horizontal", "dispenser_front"), ("dropper_front_horizontal", "dropper_front"),
        ("pumpkin_face_off", "carved_pumpkin"), ("pumpkin_face_on", "jack_o_lantern"), ("redstone_lamp_off", "redstone_lamp"),
        ("redstone_torch_on", "redstone_torch"), ("rail_normal", "rail"), ("rail_normal_turned", "rail_corner"),
        ("rail_golden", "powered_rail"), ("rail_golden_powered", "powered_rail_on"), ("rail_detector", "detector_rail"),
        ("rail_detector_powered", "detector_rail_on"), ("rail_activator", "activator_rail"), ("rail_activator_powered", "activator_rail_on"),
        ("torch_on", "torch"), ("repeater_off", "repeater"), ("comparator_off", "comparator"), ("piston_top_normal", "piston_top"),
        ("portal", "nether_portal"), ("endframe_top", "end_portal_frame_top"), ("endframe_side", "end_portal_frame_side"),
        ("endframe_eye", "end_portal_frame_eye"), ("farmland_dry", "farmland"), ("farmland_wet", "farmland_moist"),
        ("mob_spawner", "spawner"), ("trip_wire_source", "tripwire_hook"), ("trip_wire", "tripwire"),
        ("melon_stem_disconnected", "melon_stem"), ("melon_stem_connected", "attached_melon_stem"),
        ("pumpkin_stem_disconnected", "pumpkin_stem"), ("pumpkin_stem_connected", "attached_pumpkin_stem"),
        ("slime", "slime_block"), ("magma", "magma_block"), ("itemframe_background", "item_frame"), ("trapdoor", "oak_trapdoor"),
        ("door_wood_lower", "oak_door_bottom"), ("door_wood_upper", "oak_door_top"), ("door_iron_lower", "iron_door_bottom"),
        ("door_iron_upper", "iron_door_top"), ("sapling_roofed_oak", "dark_oak_sapling"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();

    // Doppelpflanzen
    for (old, new) in [("grass", "tall_grass"), ("fern", "large_fern"), ("rose", "rose_bush"), ("paeonia", "peony"), ("syringa", "lilac"), ("sunflower", "sunflower")] {
        for half in ["bottom", "top"] {
            renames.push((format!("double_plant_{old}_{half}"), format!("{new}_{half}")));
        }
    }
    renames.push(("double_plant_sunflower_front".into(), "sunflower_front".into()));
    renames.push(("double_plant_sunflower_back".into(), "sunflower_back".into()));

    // Holzarten
    for (old, new) in [("oak", "oak"), ("spruce", "spruce"), ("birch", "birch"), ("jungle", "jungle"), ("acacia", "acacia"), ("big_oak", "dark_oak")] {
        renames.push((format!("planks_{old}"), format!("{new}_planks")));
        renames.push((format!("log_{old}"), format!("{new}_log")));
        renames.push((format!("log_{old}_top"), format!("{new}_log_top")));
        renames.push((format!("leaves_{old}"), format!("{new}_leaves")));
        if old != "big_oak" {
            renames.push((format!("sapling_{old}"), format!("{new}_sapling")));
        }
        if old != "oak" {
            renames.push((format!("door_{old}_lower"), format!("{new}_door_bottom")));
            renames.push((format!("door_{old}_upper"), format!("{new}_door_top")));
        }
    }

    // Farben
    for (old, new) in COLORS {
        renames.push((format!("wool_colored_{old}"), format!("{new}_wool")));
        renames.push((format!("hardened_clay_stained_{old}"), format!("{new}_terracotta")));
        renames.push((format!("glass_{old}"), format!("{new}_stained_glass")));
        renames.push((format!("glass_pane_top_{old}"), format!("{new}_stained_glass_pane_top")));
        renames.push((format!("concrete_{old}"), format!("{new}_concrete")));
        renames.push((format!("concrete_powder_{old}"), format!("{new}_concrete_powder")));
        renames.push((format!("glazed_terracotta_{old}"), format!("{new}_glazed_terracotta")));
        renames.push((format!("shulker_top_{old}"), format!("{new}_shulker_box")));
    }
    renames
}

const COLORS: [(&str, &str); 16] = [
    ("white", "white"), ("orange", "orange"), ("magenta", "magenta"), ("light_blue", "light_blue"), ("yellow", "yellow"),
    ("lime", "lime"), ("pink", "pink"), ("gray", "gray"), ("silver", "light_gray"), ("cyan", "cyan"), ("purple", "purple"),
    ("blue", "blue"), ("brown", "brown"), ("green", "green"), ("red", "red"), ("black", "black"),
];

/// Item-Texturen, die mit 1.13 umbenannt wurden (relativ zu items/ bzw. item/).
fn flattening_item_renames() -> Vec<(String, String)> {
    let mut renames: Vec<(String, String)> = [
        ("apple_golden", "golden_apple"), ("bucket_empty", "bucket"), ("bucket_water", "water_bucket"), ("bucket_lava", "lava_bucket"),
        ("bucket_milk", "milk_bucket"), ("beef_raw", "beef"), ("beef_cooked", "cooked_beef"), ("porkchop_raw", "porkchop"),
        ("porkchop_cooked", "cooked_porkchop"), ("chicken_raw", "chicken"), ("chicken_cooked", "cooked_chicken"),
        ("mutton_raw", "mutton"), ("mutton_cooked", "cooked_mutton"), ("rabbit_raw", "rabbit"), ("rabbit_cooked", "cooked_rabbit"),
        ("fish_cod_raw", "cod"), ("fish_cod_cooked", "cooked_cod"), ("fish_salmon_raw", "salmon"), ("fish_salmon_cooked", "cooked_salmon"),
        ("fish_clownfish_raw", "tropical_fish"), ("fish_pufferfish_raw", "pufferfish"), ("potato_baked", "baked_potato"),
        ("potato_poisonous", "poisonous_potato"), ("carrot_golden", "golden_carrot"), ("melon", "melon_slice"),
        ("melon_speckled", "glistering_melon_slice"), ("spider_eye_fermented", "fermented_spider_eye"), ("seeds_wheat", "wheat_seeds"),
        ("seeds_pumpkin", "pumpkin_seeds"), ("seeds_melon", "melon_seeds"), ("book_normal", "book"), ("book_written", "written_book"),
        ("book_writable", "writable_book"), ("book_enchanted", "enchanted_book"), ("map_empty", "map"), ("map_filled", "filled_map"),
        ("fireball", "fire_charge"), ("fireworks", "firework_rocket"), ("fireworks_charge", "firework_star"),
        ("fireworks_charge_overlay", "firework_star_overlay"), ("netherbrick", "nether_brick"), ("reeds", "sugar_cane"),
        ("slimeball", "slime_ball"), ("redstone_dust", "redstone"), ("dye_powder_white", "bone_meal"), ("dye_powder_black", "ink_sac"),
        ("dye_powder_blue", "lapis_lazuli"), ("dye_powder_brown", "cocoa_beans"), ("potion_bottle_drinkable", "potion"),
        ("potion_bottle_splash", "splash_potion"), ("potion_bottle_lingering", "lingering_potion"), ("potion_bottle_empty", "glass_bottle"),
        ("door_wood", "oak_door"), ("door_iron", "iron_door"), ("minecart_normal", "minecart"), ("minecart_chest", "chest_minecart"),
        ("minecart_furnace", "furnace_minecart"), ("minecart_hopper", "hopper_minecart"), ("minecart_tnt", "tnt_minecart"),
        ("minecart_command_block", "command_block_minecart"), ("fishing_rod_uncast", "fishing_rod"), ("bow_standby", "bow"),
        ("leash", "lead"), ("chorus_fruit_popped", "popped_chorus_fruit"), ("totem", "totem_of_undying"),
        ("gold_horse_armor", "golden_horse_armor"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    for tool in ["sword", "pickaxe", "axe", "shovel", "hoe"] {
        renames.push((format!("wood_{tool}"), format!("wooden_{tool}")));
        renames.push((format!("gold_{tool}"), format!("golden_{tool}")));
    }
    for armor in ["helmet", "chestplate", "leggings", "boots"] {
        renames.push((format!("gold_{armor}"), format!("golden_{armor}")));
    }
    for disc in ["13", "cat", "blocks", "chirp", "far", "mall", "mellohi", "stal", "strad", "ward", "11", "wait"] {
        renames.push((format!("record_{disc}"), format!("music_disc_{disc}")));
    }
    for (old, new) in [("spruce", "spruce"), ("birch", "birch"), ("jungle", "jungle"), ("acacia", "acacia"), ("dark_oak", "dark_oak")] {
        renames.push((format!("door_{old}"), format!("{new}_door")));
    }
    for (old, new) in [("oak", "oak"), ("spruce", "spruce"), ("birch", "birch"), ("jungle", "jungle"), ("acacia", "acacia"), ("darkoak", "dark_oak")] {
        renames.push((format!("boat_{old}"), format!("{new}_boat")));
    }
    renames
}

/// Umbenennungen nach 1.13: (ab Format, alter Pfad, neuer Pfad) relativ zu textures/.
const LATER_RENAMES: [(u32, &str, &str); 2] = [
    (22, "block/grass", "block/short_grass"),
    (32, "item/scute", "item/turtle_scute"),
];

/// Wandelt einen Textur-Pfad relativ zu `textures/` (ohne `.png`) von einem Format ins andere.
fn convert_texture_path(path: &str, from: u32, to: u32, block: &[(String, String)], item: &[(String, String)]) -> String {
    let mut path = path.to_string();
    if from <= 3 && to >= 4 {
        // Flattening (1.13): Ordner und viele Dateinamen
        for (old_dir, new_dir, table) in [("blocks/", "block/", block), ("items/", "item/", item)] {
            if let Some(name) = path.strip_prefix(old_dir) {
                let renamed = table.iter().find(|(old, _)| old == name).map(|(_, new)| new.as_str()).unwrap_or(name);
                path = format!("{new_dir}{renamed}");
                break;
            }
        }
    } else if from >= 4 && to <= 3 {
        for (new_dir, old_dir, table) in [("block/", "blocks/", block), ("item/", "items/", item)] {
            if let Some(name) = path.strip_prefix(new_dir) {
                // Zurück auf die 1.13-Namen, dann auf die alten
                let name = LATER_RENAMES
                    .iter()
                    .find(|(_, _, new)| new.strip_prefix(new_dir) == Some(name))
                    .and_then(|(_, old, _)| old.strip_prefix(new_dir))
                    .unwrap_or(name);
                let renamed = table.iter().find(|(_, new)| new == name).map(|(old, _)| old.as_str()).unwrap_or(name);
                path = format!("{old_dir}{renamed}");
                break;
            }
        }
        return path;
    }
    for (since, old, new) in LATER_RENAMES {
        if from < since && to >= since && path == old {
            path = new.to_string();
        } else if from >= since && to < since && path == new {
            path = old.to_string();
        }
    }
    path
}

/// Wandelt einen Dateipfad im Pack um (Texturen, deren `.mcmeta` und Verweise in Modellen).
fn convert_entry_path(name: &str, from: u32, to: u32, block: &[(String, String)], item: &[(String, String)]) -> String {
    let Some(rest) = name.strip_prefix("assets/minecraft/textures/") else {
        return name.to_string();
    };
    let (stem, suffix) = if let Some(stem) = rest.strip_suffix(".png.mcmeta") {
        (stem, ".png.mcmeta")
    } else if let Some(stem) = rest.strip_suffix(".png") {
        (stem, ".png")
    } else {
        return name.to_string();
    };
    format!("assets/minecraft/textures/{}{}", convert_texture_path(stem, from, to, block, item), suffix)
}

/// Passt Textur-Verweise in Modell-JSONs an (z. B. "blocks/stone" → "block/stone").
fn convert_model_json(value: &mut serde_json::Value, from: u32, to: u32, block: &[(String, String)], item: &[(String, String)]) -> bool {
    let Some(textures) = value.get_mut("textures").and_then(|t| t.as_object_mut()) else {
        return false;
    };
    let mut changed = false;
    for texture in textures.values_mut() {
        let Some(reference) = texture.as_str() else {
            continue;
        };
        if reference.starts_with('#') {
            continue;
        }
        let (namespace, path) = match reference.split_once(':') {
            Some((ns, path)) => (Some(ns), path),
            None => (None, reference),
        };
        if namespace.is_some_and(|ns| ns != "minecraft") {
            continue;
        }
        let converted = convert_texture_path(path, from, to, block, item);
        if converted != path {
            *texture = serde_json::Value::String(match namespace {
                Some(ns) => format!("{ns}:{converted}"),
                None => converted,
            });
            changed = true;
        }
    }
    changed
}

/// Format eines Packs laut `pack.mcmeta`.
fn source_format(mcmeta: &serde_json::Value) -> Option<u32> {
    let pack = &mcmeta["pack"];
    pack["pack_format"]
        .as_u64()
        .or_else(|| pack["min_format"].as_u64())
        .or_else(|| pack["min_format"][0].as_u64())
        .map(|v| v as u32)
}

/// Liest ein Pack als (Pfad, Inhalt)-Liste – aus einem ZIP oder einem Ordner.
fn read_pack(source: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;
    let mut entries = Vec::new();
    let mut total = 0u64;
    if source.is_dir() {
        let mut stack = vec![source.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
                let path = entry.path();
                let file_type = entry.file_type().map_err(|e| e.to_string())?;
                if file_type.is_dir() {
                    stack.push(path);
                } else if file_type.is_file() {
                    let relative = path.strip_prefix(source).map_err(|e| e.to_string())?;
                    let name = relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                    total += bytes.len() as u64;
                    if total > MAX_TOTAL {
                        return Err("Das Pack ist zu groß (über 2 GB)".to_string());
                    }
                    entries.push((name, bytes));
                }
            }
        }
        return Ok(entries);
    }
    let mut zip = open_zip(source)?;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
        if file.is_dir() {
            continue;
        }
        // Nur sichere, relative Pfade übernehmen
        let Some(name) = file.enclosed_name().map(|p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")) else {
            continue;
        };
        total += file.size();
        if total > MAX_TOTAL {
            return Err("Das Pack ist zu groß (über 2 GB)".to_string());
        }
        let mut bytes = Vec::with_capacity(file.size().min(64 * 1024 * 1024) as usize);
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        entries.push((name, bytes));
    }
    // Viele Packs liegen in einem Unterordner im ZIP: auf die Ebene mit pack.mcmeta kürzen
    if !entries.iter().any(|(name, _)| name == "pack.mcmeta") {
        if let Some(prefix) = entries
            .iter()
            .find_map(|(name, _)| name.strip_suffix("pack.mcmeta").filter(|p| p.ends_with('/') && p.matches('/').count() == 1))
            .map(str::to_string)
        {
            entries = entries
                .into_iter()
                .filter_map(|(name, bytes)| Some((name.strip_prefix(&prefix)?.to_string(), bytes)))
                .collect();
        }
    }
    Ok(entries)
}

/// Alle Textur-Pfade einer Version (relativ zu textures/, ohne .png).
fn version_textures<R: Read + Seek>(zip: &zip::ZipArchive<R>) -> HashSet<String> {
    zip.file_names()
        .filter_map(|n| n.strip_prefix("assets/minecraft/textures/")?.strip_suffix(".png"))
        .map(str::to_string)
        .collect()
}

#[derive(Serialize)]
pub struct ConvertReport {
    /// Pfad der neuen Datei (ZIP)
    pub output: String,
    pub source_format: Option<u32>,
    pub target_format: PackFormat,
    pub target_version: String,
    pub files: usize,
    pub renamed: usize,
    /// Texturen, die es in der Zielversion nicht gibt (werden dort ignoriert)
    pub unknown_textures: Vec<String>,
    pub activated: bool,
}

struct Converted {
    bytes: Vec<u8>,
    source_format: Option<u32>,
    files: usize,
    renamed: usize,
    unknown_textures: Vec<String>,
}

fn convert_pack(entries: Vec<(String, Vec<u8>)>, target: PackFormat, target_textures: &HashSet<String>) -> Result<Converted, String> {
    let mcmeta: serde_json::Value = entries
        .iter()
        .find(|(name, _)| name == "pack.mcmeta")
        .and_then(|(_, bytes)| serde_json::from_slice(bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(bytes)).ok())
        .ok_or_else(|| "Keine gültige pack.mcmeta gefunden – ist das ein Resource Pack?".to_string())?;
    let from = source_format(&mcmeta);
    // Ohne Angabe wie ein Pack der Zielversion behandeln (nur pack.mcmeta erneuern)
    let from_format = from.unwrap_or(target.major);
    let block = flattening_block_renames();
    let item = flattening_item_renames();

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut written = HashSet::new();
    let mut renamed = 0;
    let mut unknown = Vec::new();
    for (name, bytes) in entries {
        let (new_name, new_bytes) = if name == "pack.mcmeta" {
            let mut meta = mcmeta.clone();
            if let Some(pack) = meta.get_mut("pack").and_then(|p| p.as_object_mut()) {
                set_pack_format(pack, target);
            }
            (name, serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?)
        } else {
            let new_name = convert_entry_path(&name, from_format, target.major, &block, &item);
            if new_name != name {
                renamed += 1;
            }
            let mut new_bytes = bytes;
            if new_name.starts_with("assets/minecraft/models/") && new_name.ends_with(".json") {
                if let Ok(mut model) = serde_json::from_slice::<serde_json::Value>(&new_bytes) {
                    if convert_model_json(&mut model, from_format, target.major, &block, &item) {
                        new_bytes = serde_json::to_vec_pretty(&model).map_err(|e| e.to_string())?;
                        renamed += 1;
                    }
                }
            }
            (new_name, new_bytes)
        };
        if !written.insert(new_name.clone()) {
            continue;
        }
        if let Some(texture) = new_name
            .strip_prefix("assets/minecraft/textures/")
            .and_then(|rest| rest.strip_suffix(".png"))
        {
            if !target_textures.is_empty() && !target_textures.contains(texture) && unknown.len() < 300 {
                unknown.push(texture.to_string());
            }
        }
        writer.start_file(new_name.as_str(), zip_options()).map_err(|e| e.to_string())?;
        writer.write_all(&new_bytes).map_err(|e| e.to_string())?;
    }
    let bytes = writer.finish().map_err(|e| e.to_string())?.into_inner();
    Ok(Converted { bytes, source_format: from, files: written.len(), renamed, unknown_textures: unknown })
}

/// Pack-Datei oder -Ordner auswählen.
#[tauri::command]
pub async fn mcutils_pick_pack(folder: bool) -> Result<Option<String>, String> {
    let picked = tokio::task::spawn_blocking(move || {
        let dialog = rfd::FileDialog::new().set_title("Resource Pack auswählen");
        if folder {
            dialog.pick_folder()
        } else {
            dialog.add_filter("Resource Pack", &["zip"]).pick_file()
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(picked.map(|p| p.to_string_lossy().to_string()))
}

fn pack_display_name(source: &Path) -> String {
    let stem = source
        .file_stem()
        .or_else(|| source.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Pack".to_string());
    safe_pack_name(&stem)
}

/// Stellt ein Pack auf die Version eines Profils um. Mit `install` landet es im Profil
/// (optional gleich aktiviert), sonst wird über einen Speichern-Dialog gefragt.
#[tauri::command]
pub async fn mcutils_convert_pack(source: String, profile_id: String, install: bool, activate: bool) -> Result<Option<ConvertReport>, String> {
    let source = PathBuf::from(source);
    if !source.exists() {
        return Err("Die Pack-Datei wurde nicht gefunden".to_string());
    }
    let profile = load_profile(&profile_id).await?;
    ensure_java_profile(&profile)?;
    let version = profile.minecraft_version.clone();
    let jar = client_jar(Some(&version)).await?;
    let file_name = format!("{} ({}).zip", pack_display_name(&source), version);

    let (converted, format) = tokio::task::spawn_blocking({
        let version = version.clone();
        let source = source.clone();
        move || -> Result<(Converted, PackFormat), String> {
            let format = pack_format(&jar, &version)?;
            let textures = open_zip(&jar).map(|zip| version_textures(&zip)).unwrap_or_default();
            let entries = read_pack(&source)?;
            Ok((convert_pack(entries, format, &textures)?, format))
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    let (output, activated) = if install {
        let path = profile.game_dir.join("resourcepacks").join(&file_name);
        write_atomic(&path, &converted.bytes)?;
        let activated = activate && enable_in_options(&profile.game_dir, &file_name, format)?;
        (path, activated)
    } else {
        let Some(path) = save_dialog(file_name).await? else {
            return Ok(None);
        };
        std::fs::write(&path, &converted.bytes).map_err(|e| format!("Pack konnte nicht gespeichert werden: {e}"))?;
        (path, false)
    };

    Ok(Some(ConvertReport {
        output: output.to_string_lossy().to_string(),
        source_format: converted.source_format,
        target_format: format,
        target_version: version,
        files: converted.files,
        renamed: converted.renamed,
        unknown_textures: converted.unknown_textures,
        activated,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lion-packs-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn format(major: u32, minor: u32) -> PackFormat {
        PackFormat { major, minor }
    }

    #[test]
    fn reads_pack_format_from_version_json() {
        let new = serde_json::json!({"pack_version": {"resource_major": 104, "resource_minor": 0, "data_major": 129}});
        assert_eq!(format_from_version_json(&new), Some(format(104, 0)));
        let old = serde_json::json!({"pack_version": {"resource": 34, "data": 48}});
        assert_eq!(format_from_version_json(&old), Some(format(34, 0)));
        assert_eq!(format_from_table("1.8.9"), Some(format(1, 0)));
        assert_eq!(format_from_table("1.12.2"), Some(format(3, 0)));
        assert_eq!(format_from_table("1.16.5"), Some(format(6, 0)));
        assert_eq!(format_from_table("1.20.4"), Some(format(22, 0)));
        assert_eq!(format_from_table("26.1"), None);
    }

    #[test]
    fn mcmeta_uses_the_right_fields_per_format() {
        let old: serde_json::Value = serde_json::from_slice(&pack_mcmeta("Test", format(34, 0))).unwrap();
        assert_eq!(old["pack"]["pack_format"], 34);
        assert!(old["pack"].get("min_format").is_none());
        let new: serde_json::Value = serde_json::from_slice(&pack_mcmeta("Test", format(104, 0))).unwrap();
        assert_eq!(new["pack"]["min_format"], serde_json::json!([104, 0]));
        assert_eq!(new["pack"]["max_format"], 104);
        assert!(new["pack"].get("pack_format").is_none());
        assert_eq!(new["pack"]["description"], "Test");
    }

    #[test]
    fn pack_names_are_safe_file_names() {
        assert_eq!(safe_pack_name("Mein Pack!"), "Mein Pack_");
        assert_eq!(safe_pack_name("../../evil"), "_.._evil");
        assert_eq!(safe_pack_name("   "), "Lion-Pack");
    }

    #[test]
    fn enables_pack_in_options_txt() {
        let dir = test_dir("options");
        std::fs::write(dir.join("options.txt"), "fov:0.0\nresourcePacks:[\"vanilla\"]\nincompatibleResourcePacks:[\"file/Test.zip\"]\n").unwrap();
        assert!(enable_in_options(&dir, "Test.zip", format(34, 0)).unwrap());
        let content = std::fs::read_to_string(dir.join("options.txt")).unwrap();
        assert!(content.contains("resourcePacks:[\"vanilla\",\"file/Test.zip\"]"));
        assert!(content.contains("incompatibleResourcePacks:[]"));
        assert!(content.starts_with("fov:0.0\n"));
        // Zweites Mal: nichts zu tun
        assert!(!enable_in_options(&dir, "Test.zip", format(34, 0)).unwrap());

        // Ohne options.txt wird sie angelegt; vor 1.13 ohne "file/"
        let old = test_dir("options-old");
        assert!(enable_in_options(&old, "Alt.zip", format(3, 0)).unwrap());
        assert_eq!(std::fs::read_to_string(old.join("options.txt")).unwrap(), "resourcePacks:[\"Alt.zip\"]\n");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&old);
    }

    #[test]
    fn converts_texture_paths_between_versions() {
        let block = flattening_block_renames();
        let item = flattening_item_renames();
        assert_eq!(convert_texture_path("blocks/planks_big_oak", 3, 34, &block, &item), "block/dark_oak_planks");
        assert_eq!(convert_texture_path("blocks/wool_colored_silver", 3, 34, &block, &item), "block/light_gray_wool");
        assert_eq!(convert_texture_path("items/wood_sword", 3, 34, &block, &item), "item/wooden_sword");
        assert_eq!(convert_texture_path("blocks/stone", 3, 34, &block, &item), "block/stone");
        // tallgrass → grass (1.13) → short_grass (1.20.3)
        assert_eq!(convert_texture_path("blocks/tallgrass", 3, 15, &block, &item), "block/grass");
        assert_eq!(convert_texture_path("blocks/tallgrass", 3, 34, &block, &item), "block/short_grass");
        assert_eq!(convert_texture_path("block/grass", 15, 34, &block, &item), "block/short_grass");
        assert_eq!(convert_texture_path("block/short_grass", 34, 15, &block, &item), "block/grass");
        // Zurück auf 1.12
        assert_eq!(convert_texture_path("block/dark_oak_planks", 34, 3, &block, &item), "blocks/planks_big_oak");
        assert_eq!(convert_texture_path("block/short_grass", 34, 3, &block, &item), "blocks/tallgrass");
        assert_eq!(convert_entry_path("assets/minecraft/textures/blocks/stonebrick.png.mcmeta", 3, 34, &block, &item),
            "assets/minecraft/textures/block/stone_bricks.png.mcmeta");
        assert_eq!(convert_entry_path("assets/other/textures/blocks/x.png", 3, 34, &block, &item), "assets/other/textures/blocks/x.png");

        let mut model = serde_json::json!({"parent": "block/cube_all", "textures": {"all": "blocks/brick", "other": "#all", "mod": "mymod:blocks/x"}});
        assert!(convert_model_json(&mut model, 3, 34, &block, &item));
        assert_eq!(model["textures"]["all"], "block/bricks");
        assert_eq!(model["textures"]["other"], "#all");
        assert_eq!(model["textures"]["mod"], "mymod:blocks/x");
    }

    fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            writer.start_file(*name, zip_options()).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn converts_an_old_pack_end_to_end() {
        let dir = test_dir("convert");
        // Pack liegt (wie oft) in einem Unterordner des ZIPs
        let source = dir.join("Old Pack.zip");
        std::fs::write(&source, zip_bytes(&[
            ("Old Pack/pack.mcmeta", br#"{"pack": {"pack_format": 3, "description": "Alt"}, "language": {}}"#),
            ("Old Pack/pack.png", b"\x89PNG\r\n\x1a\nicon"),
            ("Old Pack/assets/minecraft/textures/blocks/brick.png", b"\x89PNG\r\n\x1a\nbrick"),
            ("Old Pack/assets/minecraft/textures/blocks/made_up.png", b"\x89PNG\r\n\x1a\nx"),
        ])).unwrap();
        let entries = read_pack(&source).unwrap();
        let textures: HashSet<String> = ["block/bricks".to_string()].into_iter().collect();
        let converted = convert_pack(entries, format(104, 0), &textures).unwrap();
        assert_eq!(converted.source_format, Some(3));
        assert_eq!(converted.renamed, 2);
        assert_eq!(converted.unknown_textures, vec!["block/made_up".to_string()]);

        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(converted.bytes)).unwrap();
        let meta: serde_json::Value = serde_json::from_slice(&read_zip_bytes(&mut zip, "pack.mcmeta").unwrap()).unwrap();
        assert_eq!(meta["pack"]["min_format"], serde_json::json!([104, 0]));
        assert!(meta["pack"].get("pack_format").is_none());
        assert_eq!(meta["pack"]["description"], "Alt");
        assert!(meta.get("language").is_some());
        assert!(zip.by_name("assets/minecraft/textures/block/bricks.png").is_ok());
        assert!(zip.by_name("pack.png").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_folders_without_mcmeta() {
        let dir = test_dir("nopack");
        std::fs::write(dir.join("readme.txt"), b"hi").unwrap();
        let entries = read_pack(&dir).unwrap();
        assert!(convert_pack(entries, format(34, 0), &HashSet::new()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_creator_pack_with_animation_meta() {
        let dir = test_dir("creator");
        let jar = dir.join("client.jar");
        std::fs::write(&jar, zip_bytes(&[("assets/minecraft/textures/block/sea_lantern.png.mcmeta", br#"{"animation":{}}"#)])).unwrap();
        let png = format!("data:image/png;base64,{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b"\x89PNG\r\n\x1a\ndata"));
        let spec = PackSpec {
            name: "Test".into(),
            description: String::new(),
            icon: Some(png.clone()),
            textures: vec![
                PackTexture { path: "block/sea_lantern".into(), png: png.clone() },
                PackTexture { path: "item/stick".into(), png },
            ],
        };
        let bytes = build_creator_pack(&spec, format(34, 0), &jar).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        for name in ["pack.mcmeta", "pack.png", "assets/minecraft/textures/block/sea_lantern.png",
                     "assets/minecraft/textures/block/sea_lantern.png.mcmeta", "assets/minecraft/textures/item/stick.png"] {
            assert!(zip.by_name(name).is_ok(), "{name} fehlt");
        }
        let bad = PackSpec { name: "x".into(), description: String::new(), icon: None,
            textures: vec![PackTexture { path: "../evil".into(), png: "aGk=".into() }] };
        assert!(build_creator_pack(&bad, format(34, 0), &jar).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
