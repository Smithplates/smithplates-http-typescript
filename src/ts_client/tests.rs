use super::*;
use crate::{Strategy, core_http::http_validate};
use serde_json::json;
use std::path::Path;

fn generate(model: &Value, template: &str) -> Result<String, String> {
    let mut model = model.clone();
    model["smithy"] = "2.0".into();
    let service = "org.api#Files";
    model["shapes"][service]["type"] = "service".into();
    model["shapes"][service]["version"] = "1".into();
    let model = model::normalize(&model)?;
    let operations = model["shapes"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, shape)| shape["type"] == "operation")
        .map(|(id, _)| id.to_owned())
        .collect::<Vec<_>>();
    let view = View {
        model: &model,
        language: "typescript",
        settings: &json!({"http":{"rootNamespace":"client.sdk","client":{
            "httpLibrary": if template.starts_with("axios/") { "axios" } else { "fetch" }
        }}}),
        output: &Value::Null,
        service,
        operations: &operations,
        models: &[],
        subject: None,
        tag: Some("file_IO"),
        role: "client",
        variant: template.split('/').next().unwrap(),
        template,
        id: "",
        package: "",
        strategy: &Strategy::new("typescript")?,
        root: Path::new(env!("CARGO_MANIFEST_DIR")),
    };
    crate::external::compare_pages(view, |v, _: &mut Programs<'_>| {
        let plan = http_validate::plan(
            v.model,
            v.service,
            v.operations,
            v.language,
            v.settings,
            v.root,
            crate::BACKEND.asset,
        )?;
        let mut programs = Programs::new(plan.protected);
        programs.http_page = crate::BACKEND.http_page;
        programs.operations.insert(
            v.service,
            plan.operations.into_iter().map(|op| (op.id, op)).collect(),
        );
        render(v, &mut programs)
    })
}

#[test]
fn index_and_registries_share_client_names() {
    let model = json!({"shapes":{
        "org.api#List":{"type":"operation","traits":{
            "smithy.api#tags":["file_IO"],"smithy.api#http":{"method":"GET","uri":"/"}}}
    }});
    for template in [
        "clients/index.ssp",
        "fetch/client_registry.ssp",
        "axios/client_registry.ssp",
    ] {
        let text = generate(&model, template).unwrap();
        assert!(text.contains("FileIOApiClient"));
        assert!(text.contains("client/sdk/org/api/files/clients/fileIoClient"));
    }
}

#[test]
fn both_transports_order_parameters_and_encode_greedy_labels() {
    let model = json!({"shapes":{
        "org.api#CreateFile":{"type":"operation","input":{"target":"org.api#Request"},
            "traits":{"smithy.api#http":{"uri":"/{bucket}/{key+}","method":"put","code":204}}},
        "org.api#Request":{"type":"structure","members":{
            "key":{"target":"smithy.api#String","traits":{"smithy.api#httpLabel":{},"smithy.api#required":{}}},
            "class":{"target":"smithy.api#String","traits":{"smithy.api#httpQuery":"kind"}},
            "bucket":{"target":"smithy.api#String","traits":{"smithy.api#httpLabel":{},"smithy.api#required":{}}},
            "trace":{"target":"smithy.api#String","traits":{"smithy.api#httpHeader":"X-Trace","smithy.api#required":{}}},
            "note":{"target":"smithy.api#String"},
            "meta":{"target":"org.data#Metadata","traits":{"smithy.api#required":{}}}
        }},
        "org.data#Metadata":{"type":"structure"},
        "smithy.api#String":{"type":"string"}
    }});
    for transport in ["axios", "fetch"] {
        let text = generate(&model, &format!("{transport}/route_group_client.ssp")).unwrap();
        assert!(text.contains("export class FileIOApiClient"));
        assert!(text.contains("from \"client/sdk/org/data/metadata\""));
        assert!(text.contains(
            "trace: string,\n    bucket: string,\n    key: string,\n    class_: string | null,"
        ));
        assert!(text.contains("Promise<void>"));
        assert!(text.contains("${String(key).split(\"/\").map(encodeRfc3986).join(\"/\")}"));
        assert!(text.contains("{ \"note\": note, \"meta\": dumpApiModel(meta) }"));
        assert_eq!(
            text.contains("JSON.stringify({ \"note\":"),
            transport == "fetch"
        );
    }
}

#[test]
fn greedy_label_keeps_its_last_parameter_position_when_followed_by_another_label() {
    let model = json!({"shapes":{
        "org.api#Read":{"type":"operation","input":{"target":"org.api#Request"},
            "traits":{"smithy.api#http":{"uri":"/{key+}/{bucket}","method":"GET"}}},
        "org.api#Request":{"type":"structure","members":{
            "key":{"target":"smithy.api#String","traits":{"smithy.api#httpLabel":{},"smithy.api#required":{}}},
            "bucket":{"target":"smithy.api#String","traits":{"smithy.api#httpLabel":{},"smithy.api#required":{}}}
        }}
    }});
    for transport in ["axios", "fetch"] {
        let text = generate(&model, &format!("{transport}/route_group_client.ssp")).unwrap();
        assert!(text.contains("bucket: string,\n    key: string,"));
        assert!(text.contains(
            r#"/${String(key).split("/").map(encodeRfc3986).join("/")}/${encodeRfc3986(String(bucket))}"#
        ));
    }
}

#[test]
fn nested_document_and_response_use_payload_types() {
    let model = json!({"shapes":{
        "org.api#Write":{"type":"operation","input":{"target":"org.api#WriteInput"},"output":{"target":"org.api#Reply"},
            "traits":{"smithy.api#http":{"uri":"/write","method":"POST"}}},
        "org.api#WriteInput":{"type":"structure","members":{
            "data":{"target":"org.data#Item","traits":{"smithy.api#httpPayload":{},"smithy.api#nestedProperties":{}}}}},
        "org.api#Reply":{"type":"structure","members":{
            "result":{"target":"org.data#Item","traits":{"smithy.api#httpPayload":{}}}}},
        "org.data#Item":{"type":"structure","traits":{"smithplates.codegen.http#httpStaticHeader":{"name":"X-Tag","value":"a\"b"}}}
    }});
    let route = generate(&model, "fetch/route_group_client.ssp").unwrap();
    assert!(route.contains("data: Item,\n  ): Promise<Item>"));
    assert!(route.contains("JSON.stringify(dumpApiModel(data))"));
    let binding = generate(&model, "operation_bindings.ssp").unwrap();
    assert!(binding.contains(r#"staticHeaders: [["X-Tag", "a\"b"]]"#));
    let response = generate(&model, "client_response.ssp").unwrap();
    assert!(response.contains("parseItem as _parse_Item"));
    assert!(!response.contains("parseReply"));
}

#[test]
fn merges_service_errors_once_and_preserves_header_only_responses() {
    let model = json!({"shapes":{
        "org.api#Files":{"type":"service","errors":[{"target":"org.api#Unavailable"}]},
        "org.api#Read":{"type":"operation","errors":[{"target":"org.api#Unavailable"}],"output":{"target":"org.api#Headers"},
            "traits":{"smithy.api#http":{"method":"GET","uri":"/"}}},
        "org.api#Headers":{"type":"structure","members":{
            "etag":{"target":"smithy.api#String","traits":{"smithy.api#httpHeader":"ETag"}}}},
        "org.api#Unavailable":{"type":"structure","traits":{"smithy.api#error":"server","smithplates.codegen.http#httpProblem":{"title":"Unavailable","code":503}}}
    }});
    let binding = generate(&model, "operation_bindings.ssp").unwrap();
    assert_eq!(binding.matches("statusCode: 503,").count(), 2); // method and Smithy name
    assert!(binding.contains("mediaType: null,\n        headerBindings: [[\"etag\", \"ETag\"]]"));
    assert!(binding.contains("[[\"Content-Type\", \"application/problem+json\"]]"));
}

#[test]
fn service_auth_order_and_operation_overrides_are_independent() {
    let mut model = json!({"shapes":{
        "org.api#Files":{"type":"service","traits":{"smithy.api#httpBearerAuth":{},
            "smithy.api#auth":["smithy.api#httpBearerAuth"],"smithy.api#httpApiKeyAuth":{"name":"key","in":"query"}}},
        "org.api#List":{"type":"operation","traits":{"smithy.api#optionalAuth":{},
            "smithy.api#http":{"method":"GET","uri":"/list"}}},
        "org.api#Read":{"type":"operation","traits":{"smithy.api#auth":[],
            "smithy.api#http":{"method":"GET","uri":"/read"}}}
    }});
    let bindings = generate(&model, "operation_bindings.ssp").unwrap();
    assert!(bindings.contains("\"smithy.api#httpBearerAuth\",\n      \"smithy.api#noAuth\","));
    assert!(bindings.contains("\"read\": {\n    alternatives: [\n      \"smithy.api#noAuth\","));
    assert!(bindings.contains("location: \"query\","));
    model["shapes"]["org.api#List"]["traits"]["smithy.api#auth"] =
        json!(["smithplates.codegen.http#httpCookieAuth"]);
    assert!(
        generate(&model, "operation_bindings.ssp")
            .unwrap_err()
            .contains("not configured")
    );
}

#[test]
fn websocket_structure_without_route_labels_uses_whole_document() {
    let model = json!({"shapes":{
        "org.api#Push":{"type":"operation","input":{"target":"org.api#Notice"},
            "traits":{"smithplates.codegen.http#websocket":{},"smithy.api#http":{"uri":"/events","method":"GET"}}},
        "org.api#Notice":{"type":"structure","members":{"value":{"target":"smithy.api#String"}}},
        "smithy.api#String":{"type":"string"}
    }});
    let socket = generate(&model, "websocket_client.ssp").unwrap();
    assert!(socket.contains("send(message: Notice)"));
    assert!(socket.contains("JSON.stringify(serializeNotice(message))"));
    assert!(!socket.contains("InputMessage"));
    assert!(!socket.contains("onMessage("));
    let route = generate(&model, "fetch/route_group_client.ssp").unwrap();
    assert!(!route.contains("async push("));
}
