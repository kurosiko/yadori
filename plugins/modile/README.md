# Modile Plugin for Yadori

Self-contained WASM Component (`wasm32-wasip2`) Moodle client plugin for Yadori (see [ADR-0008](../../docs/adr/0008-modile-plugin-self-contained.md)).

## Tools (23)

- **Read tools (15, `default_policy: allow`)**:
  `get_site_info`, `list_courses`, `get_timeline_courses`, `get_course_contents`, `list_course_materials`, `list_assignments`, `get_assignment_status`, `get_grades`, `list_quizzes`, `get_quiz_access_info`, `list_quiz_attempts`, `get_quiz_attempt_review`, `list_feedbacks`, `list_choices`, `get_choice_options`.
- **Write / submit tools (8, `default_policy: ask`)**:
  `save_assignment_draft`, `submit_assignment`, `upload_assignment_file`, `start_quiz_attempt`, `save_quiz_answers`, `finish_quiz_attempt`, `submit_choice`, `submit_feedback_page`.

## Build & Pack

1. Update `permissions.network[0].host` in `manifest.json` to match your Moodle HTTPS host (for example `moodle.example.edu`).
2. Build and package:

```bash
cargo build --release --target wasm32-wasip2 -p modile
cargo run -p yadori-cli -- keygen dev.key
cargo run -p yadori-cli -- plugin pack plugins/modile --key dev.key --out modile.yadori
```

3. Install `modile.yadori` in Yadori (Android SAF or `yadori-hostd`), configure `base_url` in plugin configuration, and enter `moodle_token` (or optional `moodle_username` / `moodle_password` for in-memory `login/token.php` exchange) in masked secrets.

## Security Notes

- `moodle_token` and credentials are **never** stored in plugin KV and are **never** included in error messages or logs.
- All HTTP traffic is restricted by Yadori's Egress Guard to the HTTPS host declared in `manifest.json`.
- Write/submit tools default to `ask` (and can be temporarily allowed via `allow-until`).
- `notifications` is disabled and `notify` is not imported.
- Sites requiring interactive SSO require `host-auth` (planned post-MVP as F-36).
