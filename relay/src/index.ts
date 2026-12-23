import { Hono } from "hono";

const app = new Hono();

app.notFound((c) => c.json({ error: "not_found" }, 404));

export { app };
export default app;
