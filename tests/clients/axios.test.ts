import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import test from "node:test";
import axios from "axios";

import { createApiClients } from "generated/example/warehouseApi/client/clientRegistry";

test("axios sends encoded labels, an idempotency header and a nested JSON payload", async () => {
  const item = {
    name: "Widget",
    package: { weightKg: 1, dimensions: { lengthCm: 2, widthCm: 3, heightCm: 4 } },
  };
  const http = axios.create({
    adapter: async (config) => {
      assert.equal(config.method, "post");
      assert.equal(config.url, "https://example.test/warehouses/one/shelves/2%20a/items");
      assert.equal(config.headers["X-Idempotency-Key"], "abc");
      assert.deepEqual(JSON.parse(config.data), item);
      return {
        config,
        status: 201,
        statusText: "Created",
        headers: {},
        data: { itemId: "1", name: "Widget" },
      };
    },
  });

  const { warehouseClient } = createApiClients("https://example.test///", http);
  const result = await warehouseClient.createShelfItem(null, "abc", "one", "2 a", {
    ...item,
    description: null,
  });
  assert.deepEqual(result, { itemId: "1", name: "Widget" });
});

test("axios passes accepted error statuses to the generated parser", async (t) => {
  let status = 503;
  const server = createServer((request, response) => {
    request.resume();
    response.writeHead(status, { "Content-Type": "application/json" });
    response.end('{"message":"unavailable"}');
  });
  server.listen(0, "127.0.0.1");
  t.after(() => { server.close(); });
  await once(server, "listening");
  const address = server.address();
  assert.ok(address && typeof address === "object");
  const url = `http://127.0.0.1:${address.port}`;
  const assign = (clients: ReturnType<typeof createApiClients>) =>
    clients.warehouseClient.assignShelfSku(null, "one", "tenant", null, null, "w");
  await assert.rejects(assign(createApiClients(url)), (error: unknown) =>
    axios.isAxiosError(error) && error.response?.status === 503,
  );
  const clients = createApiClients(url, axios.create({ validateStatus: () => true }));
  assert.deepEqual(await assign(clients), { message: "unavailable" });
  status = 502;
  await assert.rejects(assign(clients), /No HTTP binding registered for response status 502/);
});
