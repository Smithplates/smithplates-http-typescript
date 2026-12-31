import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import test from "node:test";

import { OPERATION_HTTP_BINDINGS as archive } from "generated/example/api/archive/client/operationBindings";
import { createApiClients } from "generated/example/api/files/client/clientRegistry";
import { OPERATION_HTTP_BINDINGS as files } from "generated/example/api/files/client/operationBindings";

test("a shared operation inherits only its own service's errors", () => {
  assert.deepEqual(files.read, files.Read);
  assert.deepEqual(files.read.variantsByStatus, { 200: "Item", 404: "Missing", 503: "Unavailable" });
  assert.deepEqual(archive.read.variantsByStatus, { 200: "Item", 404: "Missing" });
});

test("first-tag clients send operation-specific labels and repeated queries", async (t) => {
  const requests: unknown[] = [];
  const server = createServer((request, response) => {
    requests.push([request.method, request.url, request.headers["x-trace"]]);
    response.writeHead(200, { "Content-Type": "application/json", "X-Revision": "one" });
    response.end('{"name":"item"}');
  });
  server.listen(0, "127.0.0.1");
  t.after(() => { server.close(); });
  await once(server, "listening");
  const address = server.address();
  assert.ok(address && typeof address === "object");
  const clients = createApiClients(`http://127.0.0.1:${address.port}/`);
  assert.deepEqual(Object.keys(clients), ["fileIoClient", "infoClient"]);
  assert.equal("inspect" in clients.fileIoClient, false);
  const read = await clients.fileIoClient.read("abc", "a/b", "π/a+b", ["a b", "c&"]);
  const info = await clients.infoClient.inspect(null, "a/b", "π/a+b", null);
  assert.deepEqual(requests, [
    ["GET", "/files/a%2Fb/%CF%80/a%2Bb?tag=a%20b&tag=c%26", "abc"],
    ["GET", "/info/a%2Fb/%CF%80%2Fa%2Bb", undefined],
  ]);
  assert.deepEqual(read, { name: "item", revision: "one" });
  assert.deepEqual(info, read);
});
