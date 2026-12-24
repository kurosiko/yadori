import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";

describe("relay worker", () => {
  it("returns 404 for undefined routes", async () => {
    const res = await SELF.fetch("https://relay.example.test/does-not-exist");
    expect(res.status).toBe(404);
    expect(await res.json()).toEqual({ error: "not_found" });
  });
});
