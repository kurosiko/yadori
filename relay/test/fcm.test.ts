import { describe, expect, it, vi } from "vitest";

import { sendWakePush } from "../src/fcm";

describe("FCM wake push", () => {
  it("returns mocked success when FCM_MOCK_MODE is true", async () => {
    const res = await sendWakePush({ FCM_MOCK_MODE: "true" }, "dev_1", null, "rid_1");
    expect(res).toEqual({ ok: true, mocked: true });
  });

  it("fails cleanly when token, project id, or credentials are missing", async () => {
    expect(await sendWakePush({ FCM_PROJECT_ID: "proj-test", FCM_ACCESS_TOKEN: "tok" }, "dev_1", null, "rid_1")).toEqual({
      ok: false,
    });
    expect(await sendWakePush({ FCM_ACCESS_TOKEN: "tok" }, "dev_1", "fcm-tok", "rid_2")).toEqual({
      ok: false,
    });
    expect(await sendWakePush({ FCM_PROJECT_ID: "proj-test" }, "dev_1", "fcm-tok", "rid_3")).toEqual({
      ok: false,
    });
  });

  it("sends HTTP v1 high-priority wake push with short-lived FCM_ACCESS_TOKEN", async () => {
    const fetchSpy = vi
      .spyOn(globalThis, "fetch")
      .mockResolvedValue(new Response(JSON.stringify({ name: "projects/proj-test/messages/1" }), { status: 200 }));
    try {
      const res = await sendWakePush(
        {
          FCM_PROJECT_ID: "proj-test",
          FCM_ACCESS_TOKEN: "short-lived-token",
        },
        "dev_1",
        "device-fcm-token",
        "rid_abc",
      );
      expect(res).toEqual({ ok: true, status: 200 });
      expect(fetchSpy).toHaveBeenCalledTimes(1);
      const [url, init] = fetchSpy.mock.calls[0]!;
      expect(url).toBe("https://fcm.googleapis.com/v1/projects/proj-test/messages:send");
      expect(init?.method).toBe("POST");
      const headers = init?.headers as Record<string, string>;
      expect(headers.Authorization).toBe("Bearer short-lived-token");
      expect(headers["Content-Type"]).toBe("application/json");
      expect(JSON.parse(String(init?.body))).toEqual({
        message: {
          token: "device-fcm-token",
          data: { t: "wake", rid: "rid_abc" },
          android: { priority: "high", ttl: "15s" },
        },
      });
    } finally {
      fetchSpy.mockRestore();
    }
  });
});
