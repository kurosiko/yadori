#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";

function usage() {
  console.error(`Usage:
  node scripts/soak-test.mjs --endpoint <URL> --token-env <ENV_NAME> [options]
  node scripts/soak-test.mjs --summarize <csv>

Options:
  --trials <n>          Number of wake/tool probes (default: 96)
  --interval-secs <s>   Delay between trials in seconds (default: 900)
  --tool <name>         MCP tool name to call (default: hello__greet)
  --args <json>         JSON arguments for tools/call (default: {})
  --out <csv>           Output CSV path (default: stdout)
  --timeout-ms <ms>     Per-request timeout (default: 30000)
  --dry-run             Validate config and exit without network requests
  --summarize <csv>     Re-compute summary from an existing soak CSV file
`);
}

function parseArgs(argv) {
  const opts = {
    trials: 96,
    intervalSecs: 900,
    tool: "hello__greet",
    argsJson: "{}",
    out: null,
    endpoint: null,
    tokenEnv: null,
    timeoutMs: 30_000,
    dryRun: false,
    summarize: null,
  };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--help" || a === "-h") {
      usage();
      process.exit(0);
    } else if (a === "--dry-run") {
      opts.dryRun = true;
    } else if (a === "--endpoint") {
      opts.endpoint = argv[++i];
    } else if (a === "--token-env") {
      opts.tokenEnv = argv[++i];
    } else if (a === "--trials") {
      opts.trials = Number(argv[++i]);
    } else if (a === "--interval-secs") {
      opts.intervalSecs = Number(argv[++i]);
    } else if (a === "--tool") {
      opts.tool = argv[++i];
    } else if (a === "--args") {
      opts.argsJson = argv[++i];
    } else if (a === "--out") {
      opts.out = argv[++i];
    } else if (a === "--timeout-ms") {
      opts.timeoutMs = Number(argv[++i]);
    } else if (a === "--summarize") {
      opts.summarize = argv[++i];
    } else {
      throw new Error(`Unknown option: ${a}`);
    }
  }
  return opts;
}

function percentile(values, p) {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function summarizeRows(rows) {
  const total = rows.length;
  const okRows = rows.filter((r) => r.status === "ok" && Number.isFinite(r.latency_ms));
  const successRate = total > 0 ? (okRows.length / total) * 100 : 0;
  // Treat failed/timed-out trials as Infinity when ranking percentiles so timeouts cannot hide tail latency.
  const ranked = rows.map((r) => (r.status === "ok" && Number.isFinite(r.latency_ms) ? r.latency_ms : Number.POSITIVE_INFINITY));
  const p50 = percentile(ranked, 50);
  const p95 = percentile(ranked, 95);
  const fmt = (v) => (v === null ? "n/a" : Number.isFinite(v) ? `${v}ms` : "timeout");
  return {
    total,
    ok: okRows.length,
    failed: total - okRows.length,
    success_rate_pct: Number(successRate.toFixed(2)),
    p50_ms: p50 === null || !Number.isFinite(p50) ? null : p50,
    p95_ms: p95 === null || !Number.isFinite(p95) ? null : p95,
    pass_success_rate_99: successRate >= 99.0,
    pass_p50_4000ms: p50 !== null && Number.isFinite(p50) && p50 <= 4000,
    pass_p95_8000ms: p95 !== null && Number.isFinite(p95) && p95 <= 8000,
    summary_line: `trials=${total} ok=${okRows.length} failed=${total - okRows.length} success=${successRate.toFixed(2)}% p50=${fmt(p50)} p95=${fmt(p95)}`,
  };
}

function parseCsv(text) {
  const lines = text.trim().split(/\r?\n/);
  if (lines.length < 2 || lines[0] !== "trial,timestamp_iso,status,latency_ms,http_status") {
    throw new Error("Invalid soak CSV header");
  }
  const rows = [];
  for (let i = 1; i < lines.length; i++) {
    const parts = lines[i].split(",");
    if (parts.length !== 5) {
      throw new Error(`Invalid CSV row at line ${i + 1}`);
    }
    const latency = parts[3] === "" ? null : Number(parts[3]);
    rows.push({
      trial: Number(parts[0]),
      timestamp_iso: parts[1],
      status: parts[2],
      latency_ms: latency,
      http_status: parts[4] === "" ? null : Number(parts[4]),
    });
  }
  return rows;
}

async function initMcpSession(endpoint, token, timeoutMs) {
  const res = await fetch(endpoint, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json, text/event-stream",
      Authorization: `Bearer ${token}`,
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "initialize",
      params: { protocolVersion: "2025-11-25" },
    }),
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (!res.ok) {
    throw new Error(`initialize_http_${res.status}`);
  }
  await res.text();
  const sid = res.headers.get("Mcp-Session-Id");
  if (!sid) {
    throw new Error("missing_session_id");
  }
  return sid;
}

async function callMcpTool(endpoint, token, sessionId, trial, tool, args, timeoutMs) {
  const res = await fetch(endpoint, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Accept: "application/json, text/event-stream",
      Authorization: `Bearer ${token}`,
      "Mcp-Session-Id": sessionId,
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 100 + trial,
      method: "tools/call",
      params: { name: tool, arguments: args },
    }),
    signal: AbortSignal.timeout(timeoutMs),
  });
  const text = await res.text();
  return { httpStatus: res.status, text };
}

function isRpcSuccess(text) {
  const tryCheck = (obj) => Boolean(obj && !obj.error && obj.result && obj.result.isError !== true);
  try {
    return tryCheck(JSON.parse(text));
  } catch {
    for (const block of text.split("\n\n")) {
      const line = block.split("\n").find((l) => l.startsWith("data: "));
      if (!line) continue;
      try {
        const obj = JSON.parse(line.slice("data: ".length));
        if (obj.result !== undefined || obj.error !== undefined) {
          return tryCheck(obj);
        }
      } catch {
        // Keep scanning SSE frames.
      }
    }
    return false;
  }
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.summarize) {
    const rows = parseCsv(fs.readFileSync(opts.summarize, "utf8"));
    const summary = summarizeRows(rows);
    console.log(JSON.stringify(summary));
    process.exit(summary.pass_success_rate_99 && summary.pass_p50_4000ms && summary.pass_p95_8000ms ? 0 : 1);
  }

  if (!opts.endpoint || !opts.tokenEnv) {
    usage();
    process.exit(2);
  }
  const parsedUrl = new URL(opts.endpoint);
  if (parsedUrl.protocol !== "https:" && parsedUrl.hostname !== "127.0.0.1" && parsedUrl.hostname !== "localhost") {
    throw new Error("Refusing non-HTTPS remote endpoint");
  }
  if (!Number.isInteger(opts.trials) || opts.trials <= 0) {
    throw new Error("--trials must be a positive integer");
  }
  if (!Number.isFinite(opts.intervalSecs) || opts.intervalSecs < 0) {
    throw new Error("--interval-secs must be >= 0");
  }
  if (!Number.isFinite(opts.timeoutMs) || opts.timeoutMs <= 0) {
    throw new Error("--timeout-ms must be > 0");
  }
  const toolArgs = JSON.parse(opts.argsJson);
  const token = process.env[opts.tokenEnv];
  if (!opts.dryRun && !token) {
    throw new Error(`Environment variable ${opts.tokenEnv} is unset or empty`);
  }

  if (opts.dryRun) {
    console.log(
      JSON.stringify({
        dry_run: true,
        trials: opts.trials,
        interval_secs: opts.intervalSecs,
        tool: opts.tool,
        endpoint_host: parsedUrl.host,
        token_env_present: Boolean(token),
      }),
    );
    return;
  }

  const header = "trial,timestamp_iso,status,latency_ms,http_status\n";
  let outFd = null;
  if (opts.out) {
    fs.mkdirSync(path.dirname(path.resolve(opts.out)), { recursive: true });
    outFd = fs.openSync(opts.out, "w", 0o600);
    fs.writeSync(outFd, header);
  } else {
    process.stdout.write(header);
  }

  const writeLine = (line) => {
    if (outFd !== null) {
      fs.writeSync(outFd, line + "\n");
    } else {
      process.stdout.write(line + "\n");
    }
  };

  const rows = [];
  let sessionId = null;
  const controller = new AbortController();
  for (const sig of ["SIGINT", "SIGTERM"]) {
    process.on(sig, () => controller.abort());
  }

  try {
    for (let trial = 1; trial <= opts.trials; trial++) {
      if (controller.signal.aborted) break;
      const ts = new Date().toISOString();
      const t0 = performance.now();
      let status = "error";
      let httpStatus = "";
      let latencyMs = "";

      try {
        if (!sessionId) {
          sessionId = await initMcpSession(opts.endpoint, token, opts.timeoutMs);
        }
        let resp = await callMcpTool(opts.endpoint, token, sessionId, trial, opts.tool, toolArgs, opts.timeoutMs);
        if (resp.httpStatus === 404 || resp.httpStatus === 400) {
          sessionId = await initMcpSession(opts.endpoint, token, opts.timeoutMs);
          resp = await callMcpTool(opts.endpoint, token, sessionId, trial, opts.tool, toolArgs, opts.timeoutMs);
        }
        httpStatus = String(resp.httpStatus);
        latencyMs = String(Math.round(performance.now() - t0));
        if (resp.httpStatus === 200 && isRpcSuccess(resp.text)) {
          status = "ok";
        } else if (resp.httpStatus === 401 || resp.httpStatus === 403) {
          status = "auth_error";
        } else {
          status = "rpc_error";
        }
      } catch (err) {
        status = err?.name === "TimeoutError" || err?.name === "AbortError" ? "timeout" : "network_error";
        sessionId = null;
      }

      const row = {
        trial,
        timestamp_iso: ts,
        status,
        latency_ms: latencyMs === "" ? null : Number(latencyMs),
        http_status: httpStatus === "" ? null : Number(httpStatus),
      };
      rows.push(row);
      // Security invariant: never log bearer tokens, headers, arguments, or response bodies.
      writeLine([trial, ts, status, latencyMs, httpStatus].join(","));

      if (trial < opts.trials && opts.intervalSecs > 0 && !controller.signal.aborted) {
        await delay(opts.intervalSecs * 1000, undefined, { signal: controller.signal }).catch(() => {});
      }
    }
  } finally {
    if (outFd !== null) fs.closeSync(outFd);
  }

  const summary = summarizeRows(rows);
  console.error(summary.summary_line);
  console.error(JSON.stringify(summary));
  process.exit(summary.pass_success_rate_99 && summary.pass_p50_4000ms && summary.pass_p95_8000ms ? 0 : 1);
}

main().catch((err) => {
  console.error(err?.message ?? String(err));
  process.exit(1);
});
