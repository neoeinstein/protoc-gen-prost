#![doc = include_str!("../README.md")]

use std::{collections::HashSet, str};

use prost::Message;
use prost_types::compiler::CodeGeneratorRequest;
use protoc_gen_prost::{Generator, InvalidParameter, ModuleRequestSet, Param, Params};
use tonic_build::Attributes;

use self::{generator::TonicGenerator, resolver::Resolver};

mod generator;
mod resolver;
mod util;

/// Execute the core _Prost!_ generator from a raw [`CodeGeneratorRequest`]
pub fn execute(raw_request: &[u8]) -> protoc_gen_prost::Result {
    let mut request = CodeGeneratorRequest::decode(raw_request)?;
    // Sort by path once so comment lookups can binary-search.
    for file in &mut request.proto_file {
        if let Some(info) = file.source_code_info.as_mut() {
            info.location.sort_by(|a, b| a.path.cmp(&b.path));
        }
    }
    let params = request.parameter().parse::<Parameters>()?;
    let files_to_generate: HashSet<_> = request.file_to_generate.iter().cloned().collect();

    let module_request_set = ModuleRequestSet::new(
        request.file_to_generate,
        request.proto_file,
        raw_request,
        params.default_package_filename.as_deref(),
        params.flat_output_dir,
    )?;

    let resolver = Resolver::new(params.extern_path, params.compile_well_known_types);
    let mut generator = TonicGenerator {
        resolver,
        files_to_generate,
        generate_server: !params.no_server,
        generate_client: !params.no_client,
        generate_transport: !params.no_transport,
        server_attributes: params.server_attributes,
        client_attributes: params.client_attributes,
        emit_package: !params.disable_package_emission,
        insert_include: !params.no_include,
    };

    let files = generator.generate(&module_request_set)?;

    Ok(files)
}

/// Parameters use to configure [`Generator`]s built into `protoc-gen-prost-serde`
///
/// [`Generator`]: protoc_gen_prost::generators::Generator
#[derive(Debug, Default)]
struct Parameters {
    default_package_filename: Option<String>,
    extern_path: Vec<(String, String)>,
    server_attributes: Attributes,
    client_attributes: Attributes,
    compile_well_known_types: bool,
    disable_package_emission: bool,
    no_server: bool,
    no_client: bool,
    no_transport: bool,
    no_include: bool,
    flat_output_dir: bool,
}

impl str::FromStr for Parameters {
    type Err = InvalidParameter;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut ret_val = Self::default();
        for param in Params::from_protoc_plugin_opts(s)? {
            match param {
                Param::Parameter {
                    param: "default_package_filename",
                }
                | Param::Value {
                    param: "default_package_filename",
                    ..
                } => ret_val.default_package_filename = param.value().map(|s| s.to_string()),
                Param::KeyValue {
                    param: "extern_path",
                    key: prefix,
                    value: module,
                } => ret_val.extern_path.push((prefix.to_string(), module)),
                Param::Parameter {
                    param: "compile_well_known_types",
                }
                | Param::Value {
                    param: "compile_well_known_types",
                    value: "true",
                } => ret_val.compile_well_known_types = true,
                Param::Value {
                    param: "compile_well_known_types",
                    value: "false",
                } => (),
                Param::Parameter {
                    param: "disable_package_emission",
                }
                | Param::Value {
                    param: "disable_package_emission",
                    value: "true",
                } => ret_val.disable_package_emission = true,
                Param::Value {
                    param: "disable_package_emission",
                    value: "false",
                } => (),
                Param::Parameter { param: "no_server" }
                | Param::Value {
                    param: "no_server",
                    value: "true",
                } => ret_val.no_server = true,
                Param::Value {
                    param: "no_server",
                    value: "false",
                } => (),
                Param::Parameter { param: "no_client" }
                | Param::Value {
                    param: "no_client",
                    value: "true",
                } => ret_val.no_client = true,
                Param::Value {
                    param: "no_client",
                    value: "false",
                } => (),
                Param::Parameter {
                    param: "no_transport",
                }
                | Param::Value {
                    param: "no_transport",
                    value: "true",
                } => ret_val.no_transport = true,
                Param::Value {
                    param: "no_transport",
                    value: "false",
                } => (),
                Param::Parameter {
                    param: "no_include",
                }
                | Param::Value {
                    param: "no_include",
                    value: "true",
                } => ret_val.no_include = true,
                Param::Value {
                    param: "no_include",
                    value: "false",
                } => (),
                Param::KeyValue {
                    param: "client_mod_attribute",
                    key: prefix,
                    value: attribute,
                } => ret_val
                    .client_attributes
                    .push_mod(prefix, attribute.replace(r"\,", ",").replace(r"\\", r"\")),
                Param::KeyValue {
                    param: "client_attribute",
                    key: prefix,
                    value: attribute,
                } => ret_val
                    .client_attributes
                    .push_struct(prefix, attribute.replace(r"\,", ",").replace(r"\\", r"\")),
                Param::KeyValue {
                    param: "server_mod_attribute",
                    key: prefix,
                    value: attribute,
                } => ret_val
                    .server_attributes
                    .push_mod(prefix, attribute.replace(r"\,", ",").replace(r"\\", r"\")),
                Param::KeyValue {
                    param: "server_attribute",
                    key: prefix,
                    value: attribute,
                } => ret_val
                    .server_attributes
                    .push_struct(prefix, attribute.replace(r"\,", ",").replace(r"\\", r"\")),
                Param::Parameter {
                    param: "flat_output_dir",
                }
                | Param::Value {
                    param: "flat_output_dir",
                    value: "true",
                } => ret_val.flat_output_dir = true,
                Param::Value {
                    param: "flat_output_dir",
                    value: "false",
                } => (),
                _ => return Err(InvalidParameter::from(param)),
            }
        }

        Ok(ret_val)
    }
}

#[cfg(test)]
mod tests {
    use prost_types::{
        field_descriptor_proto::{Label, Type},
        source_code_info::Location,
        DescriptorProto, FieldDescriptorProto, FileDescriptorProto, MethodDescriptorProto,
        ServiceDescriptorProto, SourceCodeInfo,
    };

    use super::*;

    fn message(name: &str, field: &str) -> DescriptorProto {
        DescriptorProto {
            name: Some(name.to_owned()),
            field: vec![FieldDescriptorProto {
                name: Some(field.to_owned()),
                number: Some(1),
                r#type: Some(Type::String as i32),
                label: Some(Label::Optional as i32),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn location(path: &[i32], leading_comments: Option<&str>) -> Location {
        Location {
            path: path.to_vec(),
            leading_comments: leading_comments.map(str::to_owned),
            ..Default::default()
        }
    }

    #[test]
    fn method_comments_survive_a_service_between_messages() {
        let request = CodeGeneratorRequest {
            file_to_generate: vec!["greeter.proto".to_owned()],
            proto_file: vec![FileDescriptorProto {
                name: Some("greeter.proto".to_owned()),
                package: Some("example.v1".to_owned()),
                syntax: Some("proto3".to_owned()),
                message_type: vec![
                    message("HelloRequest", "name"),
                    message("HelloReply", "message"),
                ],
                service: vec![ServiceDescriptorProto {
                    name: Some("Greeter".to_owned()),
                    method: vec![MethodDescriptorProto {
                        name: Some("SayHello".to_owned()),
                        input_type: Some(".example.v1.HelloRequest".to_owned()),
                        output_type: Some(".example.v1.HelloReply".to_owned()),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                source_code_info: Some(SourceCodeInfo {
                    location: vec![
                        location(&[], None),
                        location(&[12], None),
                        location(&[2], None),
                        location(&[4, 0], None),
                        location(&[4, 0, 1], None),
                        location(&[4, 0, 2, 0, 5], None),
                        location(&[4, 0, 2, 0], None),
                        location(&[4, 0, 2, 0, 1], None),
                        location(&[4, 0, 2, 0, 3], None),
                        location(&[6, 0], Some(" The greeting service.\n")),
                        location(&[6, 0, 1], None),
                        location(&[6, 0, 2, 0], Some(" Sends a greeting.\n")),
                        location(&[6, 0, 2, 0, 1], None),
                        location(&[6, 0, 2, 0, 2], None),
                        location(&[6, 0, 2, 0, 3], None),
                        location(&[4, 1], None),
                        location(&[4, 1, 1], None),
                        location(&[4, 1, 2, 0, 5], None),
                        location(&[4, 1, 2, 0], None),
                        location(&[4, 1, 2, 0, 1], None),
                        location(&[4, 1, 2, 0, 3], None),
                    ],
                }),
                ..Default::default()
            }],
            ..Default::default()
        };

        let files = execute(&request.encode_to_vec()).expect("code generation failed");
        let tonic_rs = files
            .iter()
            .find(|f| f.name().ends_with(".tonic.rs"))
            .map(|f| f.content())
            .expect("no .tonic.rs generated");
        let server_start = tonic_rs
            .find("pub mod greeter_server")
            .expect("no greeter_server module");
        let (client, server) = tonic_rs.split_at(server_start);

        assert!(
            client.contains("Sends a greeting."),
            "client lost the method comment:\n{tonic_rs}"
        );
        assert!(
            server.contains("Sends a greeting."),
            "server lost the method comment:\n{tonic_rs}"
        );
    }

    #[test]
    fn service_without_comment_gets_no_empty_doc() {
        let request = CodeGeneratorRequest {
            file_to_generate: vec!["greeter.proto".to_owned()],
            proto_file: vec![FileDescriptorProto {
                name: Some("greeter.proto".to_owned()),
                package: Some("example.v1".to_owned()),
                syntax: Some("proto3".to_owned()),
                message_type: vec![
                    message("HelloRequest", "name"),
                    message("HelloReply", "message"),
                ],
                service: vec![ServiceDescriptorProto {
                    name: Some("Greeter".to_owned()),
                    method: vec![MethodDescriptorProto {
                        name: Some("SayHello".to_owned()),
                        input_type: Some(".example.v1.HelloRequest".to_owned()),
                        output_type: Some(".example.v1.HelloReply".to_owned()),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                source_code_info: Some(SourceCodeInfo {
                    location: vec![location(&[6, 0], None), location(&[6, 0, 2, 0], None)],
                }),
                ..Default::default()
            }],
            ..Default::default()
        };

        let files = execute(&request.encode_to_vec()).expect("code generation failed");
        let tonic_rs = files
            .iter()
            .find(|f| f.name().ends_with(".tonic.rs"))
            .map(|f| f.content())
            .expect("no .tonic.rs generated");

        let lines: Vec<&str> = tonic_rs.lines().map(str::trim).collect();
        assert!(
            !lines
                .windows(2)
                .any(|w| w[0] == "///" && !w[1].starts_with("///")),
            "generated an empty doc comment:\n{tonic_rs}"
        );
    }

    #[test]
    fn package_less_service_uses_default_package_filename() {
        let mut request = CodeGeneratorRequest {
            file_to_generate: vec!["package_less.proto".to_owned()],
            proto_file: vec![FileDescriptorProto {
                name: Some("package_less.proto".to_owned()),
                syntax: Some("proto3".to_owned()),
                message_type: vec![
                    message("PingRequest", "name"),
                    message("PingResponse", "reply"),
                ],
                service: vec![ServiceDescriptorProto {
                    name: Some("PingService".to_owned()),
                    method: vec![MethodDescriptorProto {
                        name: Some("Ping".to_owned()),
                        input_type: Some(".PingRequest".to_owned()),
                        output_type: Some(".PingResponse".to_owned()),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };

        for (filename, expected) in [("_", "_.tonic.rs"), ("custom.rs", "custom.tonic.rs")] {
            request.parameter = Some(format!("default_package_filename={filename}"));
            let files = execute(&request.encode_to_vec()).expect("code generation failed");
            let insertion = files.iter().find(|f| f.name() == filename).unwrap();
            assert_eq!(insertion.content(), format!("include!(\"{expected}\");\n"));
            assert!(files.iter().any(|f| f.name() == expected));
        }
    }

    /// A file with one service, whose method uses `message_type` as request and response
    fn service_file(
        name: &str,
        package: &str,
        service: &str,
        message_type: &str,
        dependency: &[&str],
    ) -> FileDescriptorProto {
        FileDescriptorProto {
            name: Some(name.to_owned()),
            package: Some(package.to_owned()),
            syntax: Some("proto3".to_owned()),
            dependency: dependency.iter().map(|&d| d.to_owned()).collect(),
            message_type: vec![message(&format!("{service}Message"), "name")],
            service: vec![ServiceDescriptorProto {
                name: Some(service.to_owned()),
                method: vec![MethodDescriptorProto {
                    name: Some("Call".to_owned()),
                    input_type: Some(message_type.to_owned()),
                    output_type: Some(message_type.to_owned()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn imported_services_are_not_generated() {
        let mut request = CodeGeneratorRequest {
            proto_file: vec![
                service_file("other.proto", "other", "Other", ".other.OtherMessage", &[]),
                service_file(
                    "imported.proto",
                    "example",
                    "Imported",
                    ".example.ImportedMessage",
                    &[],
                ),
                service_file(
                    "target.proto",
                    "example",
                    "Target",
                    ".example.ImportedMessage",
                    &["other.proto", "imported.proto"],
                ),
            ],
            ..Default::default()
        };

        for parameter in ["", "no_include"] {
            request.parameter = Some(parameter.to_owned());

            request.file_to_generate = vec!["target.proto".to_owned()];
            let files = execute(&request.encode_to_vec()).expect("code generation failed");
            let tonic_files: Vec<_> = files
                .iter()
                .filter(|f| f.name().ends_with(".tonic.rs"))
                .collect();
            assert_eq!(tonic_files.len(), 1, "generated a file for an import");
            assert_eq!(tonic_files[0].name(), "example/example.tonic.rs");
            let content = tonic_files[0].content();
            assert!(content.contains("pub mod target_client"));
            assert!(content.contains("pub mod target_server"));
            assert!(content.contains("super::ImportedMessage"));
            assert!(
                !content.contains("pub mod imported_"),
                "generated an imported service:\n{content}"
            );

            request.file_to_generate = vec!["imported.proto".to_owned(), "target.proto".to_owned()];
            let files = execute(&request.encode_to_vec()).expect("code generation failed");
            let content = files
                .iter()
                .find(|f| f.name() == "example/example.tonic.rs")
                .map(|f| f.content())
                .expect("no .tonic.rs generated");
            assert!(content.contains("pub mod target_server"));
            assert!(content.contains("pub mod imported_server"));
        }
    }
}
