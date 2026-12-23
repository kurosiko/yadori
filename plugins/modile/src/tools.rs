use serde::Deserialize;
use serde_json::{Value, json};
use yadori_plugin_sdk::auth::{AuthFailureKind, TokenCredentials, call_with_token_recovery};
use yadori_plugin_sdk::{CallResult, ToolAnnotations, ToolDef, ToolError, text_result};

use crate::moodle::{
    ModileConfig, MoodleCredentials, MoodleError, MoodleHttp, call_function, fetch_login_token,
    push_indexed, push_name_values,
};

#[derive(Debug, Deserialize)]
struct NameValueArg {
    name: String,
    value: String,
}

fn read_annotations() -> ToolAnnotations {
    ToolAnnotations {
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: true,
    }
}

fn write_annotations(destructive: bool) -> ToolAnnotations {
    ToolAnnotations {
        read_only: false,
        destructive,
        idempotent: false,
        open_world: true,
    }
}

fn tool_def(
    name: &str,
    title: &str,
    description: &str,
    input_schema: Value,
    annotations: ToolAnnotations,
) -> ToolDef {
    ToolDef {
        name: name.to_string(),
        title: Some(title.to_string()),
        description: description.to_string(),
        input_schema: input_schema.to_string(),
        output_schema: None,
        annotations,
    }
}

pub fn list_tools() -> Vec<ToolDef> {
    let empty_obj = json!({ "type": "object", "properties": {} });
    vec![
        // --- 15 read tools ---
        tool_def(
            "get_site_info",
            "Get site info",
            "Fetches authenticated Moodle site metadata and current user id.",
            empty_obj.clone(),
            read_annotations(),
        ),
        tool_def(
            "list_courses",
            "List enrolled courses",
            "Lists courses in which the specified Moodle user is enrolled.",
            json!({
                "type": "object",
                "properties": { "user_id": { "type": "integer", "minimum": 1 } },
                "required": ["user_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "get_timeline_courses",
            "List timeline courses",
            "Lists enrolled courses by Moodle timeline classification (inprogress, future, past, all).",
            json!({
                "type": "object",
                "properties": {
                    "classification": { "type": "string", "default": "inprogress" },
                    "offset": { "type": "integer", "minimum": 0, "default": 0 }
                }
            }),
            read_annotations(),
        ),
        tool_def(
            "get_course_contents",
            "Get course contents",
            "Fetches sections and modules inside a Moodle course.",
            json!({
                "type": "object",
                "properties": { "course_id": { "type": "integer", "minimum": 1 } },
                "required": ["course_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "list_course_materials",
            "List course materials",
            "Lists downloadable files, resources, folders, and URL modules in a course.",
            json!({
                "type": "object",
                "properties": { "course_id": { "type": "integer", "minimum": 1 } },
                "required": ["course_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "list_assignments",
            "List assignments",
            "Lists assignments across one or more Moodle course ids.",
            json!({
                "type": "object",
                "properties": {
                    "course_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 }
                },
                "required": ["course_ids"]
            }),
            read_annotations(),
        ),
        tool_def(
            "get_assignment_status",
            "Get assignment submission status",
            "Fetches the current submission status for an assignment.",
            json!({
                "type": "object",
                "properties": { "assignment_id": { "type": "integer", "minimum": 1 } },
                "required": ["assignment_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "get_grades",
            "Get course grades",
            "Fetches grade items for the specified course and optional user ids.",
            json!({
                "type": "object",
                "properties": {
                    "course_id": { "type": "integer", "minimum": 1 },
                    "user_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 } }
                },
                "required": ["course_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "list_quizzes",
            "List quizzes",
            "Lists quizzes across one or more Moodle course ids.",
            json!({
                "type": "object",
                "properties": {
                    "course_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 }
                },
                "required": ["course_ids"]
            }),
            read_annotations(),
        ),
        tool_def(
            "get_quiz_access_info",
            "Get quiz access info",
            "Fetches access rules and remaining attempt constraints for a quiz.",
            json!({
                "type": "object",
                "properties": { "quiz_id": { "type": "integer", "minimum": 1 } },
                "required": ["quiz_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "list_quiz_attempts",
            "List quiz attempts",
            "Lists attempts for a Moodle quiz and user id.",
            json!({
                "type": "object",
                "properties": {
                    "quiz_id": { "type": "integer", "minimum": 1 },
                    "user_id": { "type": "integer", "minimum": 1 }
                },
                "required": ["quiz_id", "user_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "get_quiz_attempt_review",
            "Get quiz attempt review",
            "Fetches the review summary and feedback for a quiz attempt.",
            json!({
                "type": "object",
                "properties": { "attempt_id": { "type": "integer", "minimum": 1 } },
                "required": ["attempt_id"]
            }),
            read_annotations(),
        ),
        tool_def(
            "list_feedbacks",
            "List feedbacks",
            "Lists feedback activities across one or more Moodle course ids.",
            json!({
                "type": "object",
                "properties": {
                    "course_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 }
                },
                "required": ["course_ids"]
            }),
            read_annotations(),
        ),
        tool_def(
            "list_choices",
            "List choices",
            "Lists choice poll activities across one or more Moodle course ids.",
            json!({
                "type": "object",
                "properties": {
                    "course_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 }
                },
                "required": ["course_ids"]
            }),
            read_annotations(),
        ),
        tool_def(
            "get_choice_options",
            "Get choice options",
            "Fetches available options for a Moodle choice poll.",
            json!({
                "type": "object",
                "properties": { "choice_id": { "type": "integer", "minimum": 1 } },
                "required": ["choice_id"]
            }),
            read_annotations(),
        ),
        // --- 8 write / submit tools (default_policy: ask) ---
        tool_def(
            "save_assignment_draft",
            "Save assignment draft",
            "Saves an online-text or draft-file submission without finalizing.",
            json!({
                "type": "object",
                "properties": {
                    "assignment_id": { "type": "integer", "minimum": 1 },
                    "online_text": { "type": "string" },
                    "file_item_id": { "type": "integer", "minimum": 0 }
                },
                "required": ["assignment_id"]
            }),
            write_annotations(false),
        ),
        tool_def(
            "submit_assignment",
            "Submit assignment for grading",
            "Finalizes and submits an assignment draft for grading.",
            json!({
                "type": "object",
                "properties": {
                    "assignment_id": { "type": "integer", "minimum": 1 },
                    "accept_submission_statement": { "type": "boolean", "default": true }
                },
                "required": ["assignment_id"]
            }),
            write_annotations(true),
        ),
        tool_def(
            "upload_assignment_file",
            "Upload assignment draft file",
            "Uploads a base64-encoded file into the Moodle draft area.",
            json!({
                "type": "object",
                "properties": {
                    "filename": { "type": "string" },
                    "filecontent_base64": { "type": "string" },
                    "item_id": { "type": "integer", "minimum": 0, "default": 0 }
                },
                "required": ["filename", "filecontent_base64"]
            }),
            write_annotations(false),
        ),
        tool_def(
            "start_quiz_attempt",
            "Start quiz attempt",
            "Starts a new quiz attempt.",
            json!({
                "type": "object",
                "properties": {
                    "quiz_id": { "type": "integer", "minimum": 1 },
                    "force_new": { "type": "boolean", "default": false },
                    "preflight_data": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["name", "value"]
                        }
                    }
                },
                "required": ["quiz_id"]
            }),
            write_annotations(false),
        ),
        tool_def(
            "save_quiz_answers",
            "Save quiz answers",
            "Saves in-progress answers for an active quiz attempt.",
            json!({
                "type": "object",
                "properties": {
                    "attempt_id": { "type": "integer", "minimum": 1 },
                    "data": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["name", "value"]
                        }
                    },
                    "preflight_data": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["name", "value"]
                        }
                    }
                },
                "required": ["attempt_id", "data"]
            }),
            write_annotations(false),
        ),
        tool_def(
            "finish_quiz_attempt",
            "Finish quiz attempt",
            "Processes and optionally finishes a Moodle quiz attempt.",
            json!({
                "type": "object",
                "properties": {
                    "attempt_id": { "type": "integer", "minimum": 1 },
                    "finish_attempt": { "type": "boolean", "default": true },
                    "time_up": { "type": "boolean", "default": false },
                    "data": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["name", "value"]
                        }
                    },
                    "preflight_data": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["name", "value"]
                        }
                    }
                },
                "required": ["attempt_id"]
            }),
            write_annotations(true),
        ),
        tool_def(
            "submit_choice",
            "Submit choice response",
            "Submits selected option ids for a Moodle choice poll.",
            json!({
                "type": "object",
                "properties": {
                    "choice_id": { "type": "integer", "minimum": 1 },
                    "option_ids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 }
                },
                "required": ["choice_id", "option_ids"]
            }),
            write_annotations(true),
        ),
        tool_def(
            "submit_feedback_page",
            "Submit feedback page",
            "Submits responses for a page of a Moodle feedback survey.",
            json!({
                "type": "object",
                "properties": {
                    "feedback_id": { "type": "integer", "minimum": 1 },
                    "course_id": { "type": "integer", "minimum": 1 },
                    "page": { "type": "integer", "minimum": 0 },
                    "go_previous": { "type": "boolean", "default": false },
                    "responses": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "value": { "type": "string" }
                            },
                            "required": ["name", "value"]
                        }
                    }
                },
                "required": ["feedback_id", "course_id", "page"]
            }),
            write_annotations(true),
        ),
    ]
}

fn map_moodle_error(err: MoodleError) -> ToolError {
    match err {
        MoodleError::NotConfigured(msg) => ToolError::NotConfigured(msg.to_string()),
        MoodleError::InvalidConfig(msg) => ToolError::InvalidInput(msg.to_string()),
        other => ToolError::Upstream(other.to_string()),
    }
}

fn parse_args<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, ToolError> {
    let trimmed = if raw.trim().is_empty() { "{}" } else { raw };
    serde_json::from_str(trimmed)
        .map_err(|e| ToolError::InvalidInput(format!("invalid arguments: {e}")))
}

fn bool_param(v: bool) -> &'static str {
    if v { "1" } else { "0" }
}

fn to_nv_pairs(items: Vec<NameValueArg>) -> Vec<(String, String)> {
    items.into_iter().map(|i| (i.name, i.value)).collect()
}

fn filter_course_materials(sections: &Value) -> Value {
    let mut materials = Vec::new();
    if let Some(section_arr) = sections.as_array() {
        for section in section_arr {
            let section_name = section
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let Some(modules) = section.get("modules").and_then(Value::as_array) else {
                continue;
            };
            for module in modules {
                let modname = module.get("modname").and_then(Value::as_str).unwrap_or("");
                if matches!(modname, "resource" | "folder" | "url" | "page") {
                    materials.push(json!({
                        "section": section_name,
                        "id": module.get("id"),
                        "name": module.get("name"),
                        "modname": modname,
                        "url": module.get("url"),
                        "contents": module.get("contents").cloned().unwrap_or_else(|| json!([])),
                    }));
                }
            }
        }
    }
    json!({ "materials": materials })
}

enum DispatchError {
    Tool(ToolError),
    Moodle(MoodleError),
}

impl From<ToolError> for DispatchError {
    fn from(err: ToolError) -> Self {
        Self::Tool(err)
    }
}

impl From<MoodleError> for DispatchError {
    fn from(err: MoodleError) -> Self {
        Self::Moodle(err)
    }
}

impl DispatchError {
    fn into_tool_error(self) -> ToolError {
        match self {
            Self::Tool(err) => err,
            Self::Moodle(err) => map_moodle_error(err),
        }
    }
}

fn is_read_only_tool(name: &str) -> bool {
    list_tools()
        .into_iter()
        .find(|t| t.name == name)
        .is_some_and(|t| t.annotations.read_only)
}

pub fn dispatch_tool(
    name: &str,
    arguments: &str,
    config: &ModileConfig,
    token: &str,
    http: &dyn MoodleHttp,
) -> Result<CallResult, ToolError> {
    dispatch_tool_raw(name, arguments, config, token, http).map_err(DispatchError::into_tool_error)
}

/// Dispatches a tool using `moodle_token` when configured, falling back to
/// `login/token.php` once when Moodle rejects the static token and password
/// credentials are available. Write tools retry only on pre-dispatch auth
/// rejection (`webservice_access_exception`).
pub fn dispatch_tool_with_recovery(
    name: &str,
    arguments: &str,
    config: &ModileConfig,
    creds: &MoodleCredentials,
    http: &dyn MoodleHttp,
) -> Result<CallResult, ToolError> {
    let token_creds = TokenCredentials::new(creds.token.clone(), creds.has_password_credentials());
    call_with_token_recovery(
        &token_creds,
        is_read_only_tool(name),
        |tok| dispatch_tool_raw(name, arguments, config, tok, http),
        |err| match err {
            DispatchError::Moodle(e) => e.auth_failure_kind(),
            DispatchError::Tool(_) => AuthFailureKind::NotAuth,
        },
        || fetch_login_token(config, creds, http).map_err(DispatchError::Moodle),
    )
    .map_err(DispatchError::into_tool_error)
}

fn dispatch_tool_raw(
    name: &str,
    arguments: &str,
    config: &ModileConfig,
    token: &str,
    http: &dyn MoodleHttp,
) -> Result<CallResult, DispatchError> {
    let value = match name {
        "get_site_info" => {
            call_function(config, token, "core_webservice_get_site_info", vec![], http)?
        }
        "list_courses" => {
            #[derive(Deserialize)]
            struct Args {
                user_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "core_enrol_get_users_courses",
                vec![("userid".into(), args.user_id.to_string())],
                http,
            )?
        }
        "get_timeline_courses" => {
            #[derive(Deserialize)]
            struct Args {
                #[serde(default = "default_inprogress")]
                classification: String,
                #[serde(default)]
                offset: u32,
            }
            fn default_inprogress() -> String {
                "inprogress".into()
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "core_course_get_enrolled_courses_by_timeline",
                vec![
                    ("classification".into(), args.classification),
                    ("offset".into(), args.offset.to_string()),
                ],
                http,
            )?
        }
        "get_course_contents" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "core_course_get_contents",
                vec![("courseid".into(), args.course_id.to_string())],
                http,
            )?
        }
        "list_course_materials" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            let contents = call_function(
                config,
                token,
                "core_course_get_contents",
                vec![("courseid".into(), args.course_id.to_string())],
                http,
            )?;
            filter_course_materials(&contents)
        }
        "list_assignments" => {
            #[derive(Deserialize)]
            struct Args {
                course_ids: Vec<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = Vec::new();
            push_indexed(&mut params, "courseids", args.course_ids.into_iter());
            call_function(config, token, "mod_assign_get_assignments", params, http)?
        }
        "get_assignment_status" => {
            #[derive(Deserialize)]
            struct Args {
                assignment_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "mod_assign_get_submission_status",
                vec![("assignid".into(), args.assignment_id.to_string())],
                http,
            )?
        }
        "get_grades" => {
            #[derive(Deserialize)]
            struct Args {
                course_id: u64,
                #[serde(default)]
                user_ids: Vec<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = vec![("courseid".into(), args.course_id.to_string())];
            push_indexed(&mut params, "userids", args.user_ids.into_iter());
            call_function(config, token, "core_grades_get_grades", params, http)?
        }
        "list_quizzes" => {
            #[derive(Deserialize)]
            struct Args {
                course_ids: Vec<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = Vec::new();
            push_indexed(&mut params, "courseids", args.course_ids.into_iter());
            call_function(
                config,
                token,
                "mod_quiz_get_quizzes_by_courses",
                params,
                http,
            )?
        }
        "get_quiz_access_info" => {
            #[derive(Deserialize)]
            struct Args {
                quiz_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "mod_quiz_get_quiz_access_information",
                vec![("quizid".into(), args.quiz_id.to_string())],
                http,
            )?
        }
        "list_quiz_attempts" => {
            #[derive(Deserialize)]
            struct Args {
                quiz_id: u64,
                user_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "mod_quiz_get_user_attempts",
                vec![
                    ("quizid".into(), args.quiz_id.to_string()),
                    ("userid".into(), args.user_id.to_string()),
                    ("status".into(), "all".into()),
                ],
                http,
            )?
        }
        "get_quiz_attempt_review" => {
            #[derive(Deserialize)]
            struct Args {
                attempt_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "mod_quiz_get_attempt_review",
                vec![("attemptid".into(), args.attempt_id.to_string())],
                http,
            )?
        }
        "list_feedbacks" => {
            #[derive(Deserialize)]
            struct Args {
                course_ids: Vec<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = Vec::new();
            push_indexed(&mut params, "courseids", args.course_ids.into_iter());
            call_function(
                config,
                token,
                "mod_feedback_get_feedbacks_by_courses",
                params,
                http,
            )?
        }
        "list_choices" => {
            #[derive(Deserialize)]
            struct Args {
                course_ids: Vec<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = Vec::new();
            push_indexed(&mut params, "courseids", args.course_ids.into_iter());
            call_function(
                config,
                token,
                "mod_choice_get_choices_by_courses",
                params,
                http,
            )?
        }
        "get_choice_options" => {
            #[derive(Deserialize)]
            struct Args {
                choice_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "mod_choice_get_choice_options",
                vec![("choiceid".into(), args.choice_id.to_string())],
                http,
            )?
        }
        "save_assignment_draft" => {
            #[derive(Deserialize)]
            struct Args {
                assignment_id: u64,
                online_text: Option<String>,
                file_item_id: Option<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = vec![("assignmentid".into(), args.assignment_id.to_string())];
            if let Some(text) = args.online_text {
                params.push(("plugindata[onlinetext_editor][text]".into(), text));
                params.push(("plugindata[onlinetext_editor][format]".into(), "1".into()));
                params.push(("plugindata[onlinetext_editor][itemid]".into(), "0".into()));
            }
            if let Some(item_id) = args.file_item_id {
                params.push(("plugindata[files_filemanager]".into(), item_id.to_string()));
            }
            call_function(config, token, "mod_assign_save_submission", params, http)?
        }
        "submit_assignment" => {
            #[derive(Deserialize)]
            struct Args {
                assignment_id: u64,
                #[serde(default = "default_true")]
                accept_submission_statement: bool,
            }
            fn default_true() -> bool {
                true
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "mod_assign_submit_for_grading",
                vec![
                    ("assignmentid".into(), args.assignment_id.to_string()),
                    (
                        "acceptsubmissionstatement".into(),
                        bool_param(args.accept_submission_statement).into(),
                    ),
                ],
                http,
            )?
        }
        "upload_assignment_file" => {
            #[derive(Deserialize)]
            struct Args {
                filename: String,
                filecontent_base64: String,
                #[serde(default)]
                item_id: u64,
            }
            let args: Args = parse_args(arguments)?;
            call_function(
                config,
                token,
                "core_files_upload",
                vec![
                    ("contextid".into(), "0".into()),
                    ("component".into(), "user".into()),
                    ("filearea".into(), "draft".into()),
                    ("itemid".into(), args.item_id.to_string()),
                    ("filepath".into(), "/".into()),
                    ("filename".into(), args.filename),
                    ("filecontent".into(), args.filecontent_base64),
                ],
                http,
            )?
        }
        "start_quiz_attempt" => {
            #[derive(Deserialize)]
            struct Args {
                quiz_id: u64,
                #[serde(default)]
                force_new: bool,
                #[serde(default)]
                preflight_data: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = vec![
                ("quizid".into(), args.quiz_id.to_string()),
                ("forcenew".into(), bool_param(args.force_new).into()),
            ];
            push_name_values(
                &mut params,
                "preflightdata",
                &to_nv_pairs(args.preflight_data),
            );
            call_function(config, token, "mod_quiz_start_attempt", params, http)?
        }
        "save_quiz_answers" => {
            #[derive(Deserialize)]
            struct Args {
                attempt_id: u64,
                data: Vec<NameValueArg>,
                #[serde(default)]
                preflight_data: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = vec![("attemptid".into(), args.attempt_id.to_string())];
            push_name_values(&mut params, "data", &to_nv_pairs(args.data));
            push_name_values(
                &mut params,
                "preflightdata",
                &to_nv_pairs(args.preflight_data),
            );
            call_function(config, token, "mod_quiz_save_attempt", params, http)?
        }
        "finish_quiz_attempt" => {
            #[derive(Deserialize)]
            struct Args {
                attempt_id: u64,
                #[serde(default = "default_true")]
                finish_attempt: bool,
                #[serde(default)]
                time_up: bool,
                #[serde(default)]
                data: Vec<NameValueArg>,
                #[serde(default)]
                preflight_data: Vec<NameValueArg>,
            }
            fn default_true() -> bool {
                true
            }
            let args: Args = parse_args(arguments)?;
            let mut params = vec![
                ("attemptid".into(), args.attempt_id.to_string()),
                (
                    "finishattempt".into(),
                    bool_param(args.finish_attempt).into(),
                ),
                ("timeup".into(), bool_param(args.time_up).into()),
            ];
            push_name_values(&mut params, "data", &to_nv_pairs(args.data));
            push_name_values(
                &mut params,
                "preflightdata",
                &to_nv_pairs(args.preflight_data),
            );
            call_function(config, token, "mod_quiz_process_attempt", params, http)?
        }
        "submit_choice" => {
            #[derive(Deserialize)]
            struct Args {
                choice_id: u64,
                option_ids: Vec<u64>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = vec![("choiceid".into(), args.choice_id.to_string())];
            push_indexed(&mut params, "responses", args.option_ids.into_iter());
            call_function(
                config,
                token,
                "mod_choice_submit_choice_response",
                params,
                http,
            )?
        }
        "submit_feedback_page" => {
            #[derive(Deserialize)]
            struct Args {
                feedback_id: u64,
                course_id: u64,
                page: u64,
                #[serde(default)]
                go_previous: bool,
                #[serde(default)]
                responses: Vec<NameValueArg>,
            }
            let args: Args = parse_args(arguments)?;
            let mut params = vec![
                ("feedbackid".into(), args.feedback_id.to_string()),
                ("courseid".into(), args.course_id.to_string()),
                ("page".into(), args.page.to_string()),
                ("goprevious".into(), bool_param(args.go_previous).into()),
            ];
            push_name_values(&mut params, "responses", &to_nv_pairs(args.responses));
            call_function(config, token, "mod_feedback_process_page", params, http)?
        }
        other => {
            return Err(DispatchError::Tool(ToolError::InvalidInput(format!(
                "unknown tool: {other}"
            ))));
        }
    };
    Ok(text_result(value.to_string()))
}
