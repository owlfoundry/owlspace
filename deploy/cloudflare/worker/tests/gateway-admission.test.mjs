import assert from "node:assert/strict";
import { once } from "node:events";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import {
  workspace,
  memberId,
  taggedId,
  machinePath,
  machineHeaders,
  browserPath,
  browserHeaders,
  until,
  hold,
  coreFixture,
  gateway,
  rejectSocket,
  connect,
} from "./gateway-fixture.mjs";

test(
  "WorkspaceHub bounds Browser admission before Core auth",
  { timeout: 45_000 },
  async (t) => {
    const core = await coreFixture(t);
    const { address } = await gateway(t, "wrangler", core, 2, 2);
    const legacy = await connect(
      t,
      address,
      `/__fixture/legacy-browser?workspace_id=${workspace}`,
      {},
    );
    const initialInstance = legacy.upgrade.headers["x-fixture-hub-instance"];
    assert.ok(initialInstance);
    // Let workerd's 10-second idle timer evict the object. The same socket
    // must answer from a new instance before we use it to fill a quota slot.
    await delay(11_000);
    legacy.socket.send("fixture:hub-instance");
    const resumedInstance = await until(
      () => legacy.inbox[0],
      "hibernated Browser socket to resume",
    );
    assert.notEqual(resumedInstance, initialInstance);

    const gate = hold();
    core.state.holdBrowserAuth = gate;
    const pending = rejectSocket(
      address,
      browserPath,
      browserHeaders(memberId),
      401,
    );
    try {
      await until(() => core.state.auth.length === 1, "held Browser auth");
      const beforeOverflow = core.state.requests.length;
      const headers = await rejectSocket(
        address,
        browserPath,
        browserHeaders(taggedId),
        503,
      );
      assert.equal(headers["retry-after"], "1");
      assert.deepEqual(
        core.state.requests.slice(beforeOverflow),
        [],
        "overflow never reaches Core",
      );
      await connect(t, address, machinePath("unlimited"), machineHeaders);
      assert.deepEqual(core.state.auth, ["browser", "machine"]);
    } finally {
      gate.release(401);
      await pending;
    }
    await connect(t, address, browserPath, browserHeaders(memberId));
    await rejectSocket(address, browserPath, browserHeaders(taggedId), 503);
    const closed = once(legacy.socket, "close");
    legacy.socket.close();
    await closed;
    await connect(t, address, browserPath, browserHeaders(taggedId));
    assert.deepEqual(core.state.auth, [
      "browser",
      "machine",
      "browser",
      "browser",
    ]);
  },
);
