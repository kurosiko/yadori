export const SUPPORTED_MCP_VERSIONS = ["2025-11-25", "2025-06-18"] as const;
export const LATEST_MCP_VERSION = "2025-11-25";

export const JSONRPC_PARSE_ERROR = -32700;
export const JSONRPC_INVALID_REQUEST = -32600;
export const JSONRPC_METHOD_NOT_FOUND = -32601;
export const JSONRPC_INVALID_PARAMS = -32602;
export const JSONRPC_INTERNAL_ERROR = -32603;

export function negotiateMcpVersion(requested: unknown): string {
  if (typeof requested === "string") {
    for (const v of SUPPORTED_MCP_VERSIONS) {
      if (requested === v) return v;
    }
  }
  return LATEST_MCP_VERSION;
}

export function jsonRpcResult(id: unknown, result: unknown) {
  return {
    jsonrpc: "2.0" as const,
    id,
    result,
  };
}

export function jsonRpcError(id: unknown, code: number, message: string, data?: unknown) {
  const error: Record<string, unknown> = { code, message };
  if (data !== undefined) {
    error.data = data;
  }
  return {
    jsonrpc: "2.0" as const,
    id,
    error,
  };
}

export function deviceOfflineToolResult(id: unknown) {
  return jsonRpcResult(id, {
    content: [
      {
        type: "text",
        text: "Device did not respond (phone may be offline).",
      },
    ],
    structuredContent: {
      error: {
        code: "device_offline",
        message: "Device did not respond (phone may be offline).",
      },
    },
    isError: true,
  });
}

export function formatSseEvent(payload: unknown): string {
  return `event: message\ndata: ${JSON.stringify(payload)}\n\n`;
}
