use serde_json::{Value, json};
use smithplates_http_typescript::{BACKEND, generate};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::tempdir;

const BIN: &str = env!("CARGO_BIN_EXE_smithplates-http-typescript");

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn settings(transport: &str) -> Value {
    let mut config = fixture("settings");
    config["typescript"]["http"]["client"]["httpLibrary"] = transport.into();
    config
}

fn cli(root: &Path, model: &Value, config: &Value, out: &Path) -> Output {
    fs::write(root.join("settings.json"), config.to_string()).unwrap();
    fs::write(root.join("model.json"), model.to_string()).unwrap();
    Command::new(BIN)
        .current_dir(root)
        .env_remove("SMITHY_ROOT_DIR")
        .args(["--settings", "settings.json", "--output"])
        .arg(out)
        .stdin(fs::File::open(root.join("model.json")).unwrap())
        .output()
        .unwrap()
}

fn reject(root: &Path, model: &Value, config: &Value, reason: &str) {
    let error = generate(model, config, root).unwrap_err();
    assert!(error.message.contains(reason), "{reason}: {error}");
    let output = root.join("failed");
    let run = cli(root, model, config, &output);
    assert!(!run.status.success());
    assert!(run.stdout.is_empty());
    let stderr = String::from_utf8(run.stderr).unwrap();
    assert!(stderr.contains(&error.to_string()), "{stderr}");
    assert!(!output.exists(), "published invalid input: {error}");
}

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut result = BTreeMap::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                result.insert(
                    path.strip_prefix(root).unwrap().into(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    result
}

#[test]
fn standalone_and_checked_pages_match_embedded_generation() {
    for (model, transport) in [
        ("warehouse", "fetch"),
        ("warehouse", "axios"),
        ("auth", "fetch"),
        ("chat", "fetch"),
        ("chat", "axios"),
        ("grouped", "fetch"),
        ("grouped", "axios"),
    ] {
        let temp = tempdir().unwrap();
        let root = temp.path();
        let mut config = if model == "grouped" {
            fixture("grouped-settings")
        } else {
            fixture("settings")
        };
        config["typescript"]["http"]["client"]["httpLibrary"] = transport.into();
        let model = fixture(model);
        let expected = generate(&model, &config, root).unwrap();
        assert!(!expected.artifacts.is_empty());
        assert!(expected.warnings.is_empty());
        config["typescript"]["enableExternalTemplates"] = true.into();
        config["typescript"]["templateSourcesDirectory"] =
            json!(Path::new(env!("CARGO_MANIFEST_DIR")).join("templates"));
        let out = root.join("out");
        let result = cli(root, &model, &config, &out);
        assert!(result.status.success(), "{result:?}");
        assert!(result.stderr.is_empty() && result.stdout.is_empty());
        assert_eq!(files(&out), expected.artifacts);
    }
}

#[test]
fn split_groups_preserve_combined_bytes_and_namespace_imports() {
    let model = fixture("grouped");
    for library in ["fetch", "axios"] {
        let mut config = settings(library);
        config["typescript"]["http"]["rootNamespace"] = "app.sdk".into();
        let combined = generate(&model, &config, Path::new(".")).unwrap();
        config["typescript"]["http"]["outputs"] =
            fixture("grouped-settings")["typescript"]["http"]["outputs"].take();
        let split = generate(&model, &config, Path::new(".")).unwrap();
        assert_eq!(split.artifacts.len(), combined.artifacts.len());
        for (path, bytes) in &split.artifacts {
            let joined = match path.strip_prefix("models/generated") {
                Ok(suffix) => Path::new("src/generated").join(suffix),
                Err(_) => path.clone(),
            };
            assert_eq!(&combined.artifacts[&joined], bytes, "{}", path.display());
        }
        let source = |path: &str| std::str::from_utf8(&split.artifacts[Path::new(path)]).unwrap();
        let client = source("src/generated/example/api/files/clients/fileIoClient.ts");
        assert!(client.contains(r#"from "app/sdk/example/data/item""#));
        assert!(client.contains("class_: string[] | null"));
        assert!(!client.contains("async inspect("));
        let problem = source("models/generated/example/data/unavailable.ts");
        assert!(problem.contains(r#"from "app/sdk/smithplates/codegen/http/httpProblem""#));
        assert!(problem.contains("extends HttpProblem"));
    }
}

#[test]
fn selectors_use_the_first_tag_and_keep_auth_scoped_to_the_service() {
    let mut model = fixture("grouped");
    model["shapes"]["example.api#Files"]["traits"]["smithy.api#httpBearerAuth"] = json!({});
    model["shapes"]["example.api#Inspect"]["traits"]["smithy.api#auth"] = json!([]);
    let mut config = settings("fetch");
    let result = generate(&model, &config, Path::new(".")).unwrap();
    for (service, authenticated) in [("files", true), ("archive", false)] {
        let path = format!("src/generated/example/api/{service}/clients/fileIoClient.ts");
        let client = std::str::from_utf8(&result.artifacts[Path::new(&path)]).unwrap();
        assert_eq!(client.contains("applyOperationAuth("), authenticated);
    }
    config["typescript"]["http"]["outputs"][0]["tags"] = json!(["secondary"]);
    let omitted = generate(&model, &config, Path::new(".")).unwrap();
    assert!(omitted.artifacts.is_empty());
    config["typescript"]["http"]["outputs"][0]["tags"] = json!(["info"]);
    let selected = generate(&model, &config, Path::new(".")).unwrap();
    let emitted = |suffix: &str| selected.artifacts.keys().any(|p| p.ends_with(suffix));
    assert!(emitted("files/clients/infoClient.ts"));
    assert!(!emitted("fileIoClient.ts"));
    assert!(!emitted("missing.ts"));

    let path = Path::new("src/generated/example/api/files/clients/infoClient.ts");
    let public = std::str::from_utf8(&selected.artifacts[path]).unwrap();
    assert!(public.contains("authProvider?: AuthProvider"));
    assert!(!public.contains("applyOperationAuth"));
    config["typescript"]["http"]["client"]["httpLibrary"] = "axios".into();
    let selected = generate(&model, &config, Path::new(".")).unwrap();
    let public = std::str::from_utf8(&selected.artifacts[path]).unwrap();
    assert!(!public.contains("AuthProvider"));
    config["typescript"]["http"]["outputs"][0]["tags"] = json!(["file_IO"]);
    reject(
        tempdir().unwrap().path(),
        &model,
        &config,
        "authenticated REST operation 'Read'",
    );
}

#[test]
fn requires_an_explicit_transport_and_async_mode() {
    let temp = tempdir().unwrap();
    let model = fixture("warehouse");
    let mut config = settings("fetch");
    for (client, reason) in [
        (json!({}), "requires an explicit selection"),
        (json!({"httpLibrary":"unknown"}), "unknown deck variant"),
        (json!({"httpLibrary":"fetch","mode":"sync"}), "fetch.sync"),
        (json!({"httpLibrary":"axios","mode":"both"}), "axios.sync"),
        (
            json!({"httpLibrary":"fetch","mode":"other"}),
            "unsupported HTTP client mode",
        ),
    ] {
        config["typescript"]["http"]["client"] = client;
        reject(temp.path(), &model, &config, reason);
    }
}

#[test]
fn rejects_ambiguous_statuses_and_unsupported_bodies_before_publication() {
    let temp = tempdir().unwrap();
    let mut ambiguous = fixture("grouped");
    ambiguous["shapes"]["example.data#Unavailable"]["traits"]["smithplates.codegen.http#httpProblem"]
        ["code"] = json!(404);
    let mut binary = fixture("grouped");
    binary["shapes"]["example.data#Missing"]["members"] = json!({
        "value":{"target":"smithy.api#Blob","traits":{"smithy.api#httpPayload":{}}}
    });
    let mut scalar = fixture("grouped");
    scalar["shapes"]["example.data#Color"] = json!({"type":"enum","members":{
        "RED":{"target":"smithy.api#Unit","traits":{"smithy.api#enumValue":"red"}}
    }});
    scalar["shapes"]["example.data#Item"]["members"] = json!({
        "value":{"target":"example.data#Color","traits":{"smithy.api#httpPayload":{}}}
    });
    let mut structured = fixture("grouped");
    structured["shapes"]["example.data#Details"] = json!({"type":"structure","members":{
        "text":{"target":"smithy.api#String"}
    }});
    structured["shapes"]["example.data#Item"]["members"] = json!({
        "details":{"target":"example.data#Details","traits":{"smithy.api#httpPayload":{}}}
    });
    let mut with_header = structured.clone();
    with_header["shapes"]["example.data#Item"]["members"]["trace"] = json!({
        "target":"smithy.api#String","traits":{"smithy.api#httpHeader":"X-Trace"}
    });
    let mut error = structured.clone();
    error["shapes"]["example.data#Missing"]["members"] =
        structured["shapes"]["example.data#Item"]["members"].clone();
    for library in ["fetch", "axios"] {
        let config = settings(library);
        generate(&structured, &config, temp.path()).unwrap();
        reject(
            temp.path(),
            &with_header,
            &config,
            "without dynamic headers",
        );
        reject(temp.path(), &error, &config, "@httpPayload on error");
        reject(
            temp.path(),
            &ambiguous,
            &config,
            "uniquely identify a response model",
        );
        reject(temp.path(), &binary, &config, "blob HTTP payload on error");
        reject(
            temp.path(),
            &scalar,
            &config,
            "requires a structure or union",
        );
    }
}

#[test]
fn rejects_unsupported_auth_and_payloads_before_opening_pages_or_publishing() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let mut socket = fixture("chat");
    socket["shapes"]["example#ChatApi"]["traits"]["smithy.api#httpBearerAuth"] = json!({});
    let mut binary_input = fixture("warehouse");
    binary_input["shapes"]["example#AssignShelfSkuInput"]["members"]["sku"] = json!({
        "target":"smithy.api#Blob","traits":{"smithy.api#required":{},"smithy.api#httpPayload":{}}
    });
    let mut binary_output = fixture("warehouse");
    binary_output["shapes"]["example#ShelfSkuOutput"]["members"] = json!({
        "data":{"target":"smithy.api#Blob","traits":{"smithy.api#httpPayload":{}}}
    });
    let mut signed = fixture("warehouse");
    let input = &mut signed["shapes"]["example#AssignShelfSkuInput"]["members"];
    input["requestId"]["traits"]["smithy.api#required"] = json!({});
    input["sku"]["traits"]["smithy.api#httpPayload"] = json!({});
    input["sku"]["traits"]["smithplates.codegen.http#signedBy"] = "requestId".into();

    for library in ["fetch", "axios"] {
        let mut config = settings(library);
        config["typescript"]["enableExternalTemplates"] = true.into();
        config["typescript"]["templateSourcesDirectory"] = "missing-pages".into();
        if library == "axios" {
            reject(
                root,
                &fixture("auth"),
                &config,
                "not supported by HTTP target 'axios'",
            );
        }
        reject(root, &socket, &config, "authenticated WebSocket");
        reject(root, &binary_input, &config, "blob HTTP payload");
        reject(root, &binary_output, &config, "blob HTTP payload");
        reject(
            root,
            &signed,
            &config,
            "@signedBy on 'AssignShelfSku' requires",
        );
        config["typescript"]["http"]["outputs"][0]["targets"] = json!(["models"]);
        reject(root, &binary_output, &config, "blob HTTP payload");
        if library == "axios" {
            reject(root, &fixture("auth"), &config, "authenticated REST");
        }
    }
}

fn copy_pages(root: &Path) {
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    for (path, bytes) in files(&templates) {
        let key = path.to_str().unwrap().replace('\\', "/");
        assert_eq!((BACKEND.http_page)(&key), Some(bytes.as_slice()));
        let copy = root.join("pages").join(path);
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::write(copy, bytes).unwrap();
    }
}

#[test]
fn page_and_include_edits_are_checked_and_reload_after_failure() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    copy_pages(root);
    let model = fixture("warehouse");
    let mut protected = model.clone();
    protected["shapes"]["example#WarehouseApi"]["traits"]["smithy.api#httpBearerAuth"] = json!({});
    for library in ["fetch", "axios"] {
        let mut config = settings(library);
        let original = generate(&model, &config, root).unwrap();
        config["typescript"]["enableExternalTemplates"] = true.into();
        config["typescript"]["templateSourcesDirectory"] = "pages".into();
        for (file, marker, needle) in [
            (
                "ts_client/route_group.ts",
                "// {{ class }}",
                "export class WarehouseApiClient",
            ),
            (
                "ts_client/encode.ts",
                "// encoded",
                "function encodeRfc3986",
            ),
            (
                "ts_models/index.ts",
                "// shared",
                "// Generated by smithplates HTTP codegen.",
            ),
            (
                "ts_client/model_validation.ts",
                "// verbatim",
                "function dumpApiModel",
            ),
        ] {
            let path = root.join("pages").join(file);
            let source = fs::read_to_string(&path).unwrap();
            let edited = format!("{marker}\n{source}");
            fs::write(&path, &edited).unwrap();
            let mut expected = original.artifacts.clone();
            let mut changes = 0;
            for (dest, bytes) in &mut expected {
                let text = std::str::from_utf8(bytes).unwrap();
                if !text.contains(needle)
                    || (file == "ts_models/index.ts"
                        && dest.starts_with("src/generated/example/warehouseApi"))
                {
                    continue;
                }
                changes += 1;
                let prefix = marker.replace("{{ class }}", "WarehouseApiClient");
                let updated = if file == "ts_client/encode.ts" {
                    text.replace(needle, &format!("{prefix}\n{needle}"))
                } else {
                    format!("{prefix}\n{text}")
                };
                *bytes = updated.into_bytes();
            }
            assert!(changes > 0, "{file}");
            assert_eq!(
                generate(&model, &config, root).unwrap().artifacts,
                expected,
                "{file}"
            );
            if library == "fetch" {
                reject(root, &protected, &config, "unmodified bundled HTTP");
            }
            let invalid = "{% if false %}{{ unknown_field }}{% endif %}";
            fs::write(&path, invalid).unwrap();
            if file.ends_with("model_validation.ts") {
                let result = generate(&model, &config, root).unwrap();
                assert!(result.artifacts.values().any(|b| b == invalid.as_bytes()));
            } else {
                reject(root, &model, &config, "unknown_field");
                fs::write(&path, "{% if true %}").unwrap();
                reject(root, &model, &config, "expected `endif`");
            }
            fs::write(path, source).unwrap();
            assert_eq!(generate(&model, &config, root).unwrap(), original);
        }
    }
}

#[test]
fn external_deck_rechecks_includes_and_protects_auth() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let deck = root.join("views");
    fs::create_dir(&deck).unwrap();
    let mut config = settings("fetch");
    config["typescript"]["enableExternalTemplates"] = true.into();
    config["typescript"]["http"]["client"]["additionalTemplatesDirectory"] = "views".into();
    fs::write(
        deck.join("outputs.json"),
        json!({"shared":[{
            "id":"custom.index","overrides":"typescript.http.client.clients_index",
            "artifactKind":"src","template":"index.txt","binding":{"type":"service"},
            "outputPath":"{{smithyNamespaceDir}}/{{serviceModuleName}}/clients/index.ts"
        }]})
        .to_string(),
    )
    .unwrap();
    fs::write(deck.join("index.txt"), "// {% include \"label.txt\" %}").unwrap();
    let label = deck.join("label.txt");
    let model = fixture("warehouse");
    let path = Path::new("src/generated/example/warehouseApi/clients/index.ts");
    for name in ["API", "SDK"] {
        fs::write(&label, format!("{name} {{{{ service.name }}}}")).unwrap();
        let result = generate(&model, &config, root).unwrap();
        assert_eq!(
            result.artifacts[path],
            format!("// {name} WarehouseApi").as_bytes()
        );
        fs::write(&label, "{% if false %}{{ class(true) }}{% endif %}").unwrap();
        reject(root, &model, &config, "expected Text");
    }
    reject(root, &fixture("auth"), &config, "authenticated REST");
}
