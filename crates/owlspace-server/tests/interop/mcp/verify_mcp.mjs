import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { request } from 'node:http';
import { join, dirname } from 'node:path';
import { Readable } from 'node:stream';
import { fileURLToPath } from 'node:url';

import { Client, StreamableHTTPClientTransport } from '@modelcontextprotocol/client';
import { SKILLS_EXTENSION_ID, SkillsClient } from '@modelcontextprotocol/client/ext/skills';
import { Client as LegacyClient } from '@modelcontextprotocol/sdk/client/index.js';
import { StreamableHTTPClientTransport as LegacyTransport } from '@modelcontextprotocol/sdk/client/streamableHttp.js';

function packageVersion(specifier, name) {
    let dir = dirname(fileURLToPath(import.meta.resolve(specifier)));
    for (;;) {
        try {
            const pkg = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
            if (pkg.name === name) return pkg.version;
        } catch (error) {
            if (error.code !== 'ENOENT') throw error;
        }
        const parent = dirname(dir);
        assert.notEqual(parent, dir, `missing package manifest for ${name}`);
        dir = parent;
    }
}

assert.equal(process.versions.node.split('.')[0], '24');
const modernVersion = packageVersion('@modelcontextprotocol/client', '@modelcontextprotocol/client');
const legacyVersion = packageVersion('@modelcontextprotocol/sdk/client/index.js', '@modelcontextprotocol/sdk');
assert.equal(modernVersion, '2.5.0');
assert.equal(legacyVersion, '1.32.2');
console.log(`Node ${process.versions.node}: @modelcontextprotocol/client@${modernVersion}, @modelcontextprotocol/sdk@${legacyVersion}`);

const [core, gateway, workspace, targetAgent] = process.argv.slice(2);
const authorization = `Bearer ${process.env.OWLSPACE_MCP_TEST_TOKEN}`;
const uri = `owlspace://workspace/${workspace}`;
const info = { name: 'owlspace-mcp-interop', version: '1.0.0' };

// The fixture's public authority is localhost:8080, while its listening sockets
// use ephemeral ports. Node fetch overwrites Host; node:http preserves it.
// Both SDKs still own lifecycle, serialization, protocol headers, and decoding.
function transportFetch(endpoint, events, key) {
    return (input, init = {}) => new Promise((resolve, reject) => {
        const url = new URL(input);
        assert.equal(url.href, endpoint);
        const rpc = typeof init.body === 'string' ? JSON.parse(init.body) : null;
        const headers = new Headers(init.headers);
        headers.set('host', 'localhost:8080');
        if (rpc?.params?.arguments?.tool === 'automation.create_schedule') headers.set('idempotency-key', key);
        const req = request(url, { method: init.method, headers: Object.fromEntries(headers), signal: init.signal }, (res) => {
            const responseHeaders = new Headers();
            for (const [name, value] of Object.entries(res.headers)) {
                if (value != null) responseHeaders.set(name, String(value));
            }
            events.push({ rpc, headers, responseHeaders, status: res.statusCode });
            resolve(new Response(Readable.toWeb(res), { status: res.statusCode, headers: responseHeaders }));
        });
        req.on('error', reject);
        req.end(init.body);
    });
}

function assertStateless(events) {
    for (const { headers, responseHeaders } of events) {
        assert.equal(headers.has('mcp-session-id'), false);
        assert.equal(responseHeaders.has('mcp-session-id'), false);
    }
}

async function verifyModern(endpoint, label) {
    const events = [];
    const transport = new StreamableHTTPClientTransport(new URL(endpoint), {
        fetch: transportFetch(endpoint, events, `${label}-typescript-interop`),
        requestInit: { headers: { authorization } },
    });
    const client = new Client(info, {
        versionNegotiation: { mode: { pin: '2026-07-28' } },
        capabilities: { extensions: { [SKILLS_EXTENSION_ID]: {} } },
    });
    try {
        await client.connect(transport);
        assert(client.getDiscoverResult()?.supportedVersions.includes('2026-07-28'));
        assert(events.some(({ rpc }) => rpc?.method === 'server/discover'));
        const { tools } = await client.listTools();
        assert.deepEqual(tools.map(({ name }) => name), ['discover_tools', 'call_read_tool', 'call_write_tool']);
        const discovery = await client.callTool({ name: 'discover_tools', arguments: { workspace_id: workspace, tools: ['automation.create_schedule'] } });
        assert.equal(discovery.structuredContent.items[0].effect, 'write');
        const boards = await client.callTool({ name: 'call_read_tool', arguments: { workspace_id: workspace, tool: 'kanban.list_boards' } });
        assert(Array.isArray(boards.structuredContent.items));
        const reads = events.find(({ rpc }) => rpc?.params?.arguments?.tool === 'kanban.list_boards');
        assert.equal(reads.headers.get('mcp-param-workspace-id'), workspace);

        const result = await client.callTool({
            name: 'call_write_tool',
            arguments: { workspace_id: workspace, tool: 'automation.create_schedule', arguments: {
                name: `TypeScript interop ${label}`,
                timing: { kind: 'once', once_at: new Date(Date.now() + 20 * 60_000).toISOString() },
                timezone: 'UTC',
                prompt: 'Test scheduled coordination',
                target_agent_ids: [targetAgent],
            } },
        });
        assert.equal(result.isError ?? false, false);
        assert.equal(typeof result.structuredContent.id, 'string');
        const write = events.find(({ rpc }) => rpc?.params?.arguments?.tool === 'automation.create_schedule');
        assert.match(write.responseHeaders.get('content-type'), /^application\/json/);
        const wake = write.responseHeaders.get('x-owlspace-next-wake-at');
        if (label === 'Core') assert(Number.isFinite(Date.parse(wake)), 'Core publishes a committed wake deadline');
        else assert.equal(wake, null, 'Gateway strips the internal wake header');

        const resource = await client.readResource({ uri });
        assert.equal(resource.contents[0].uri, uri);
        const skills = new SkillsClient(client);
        assert(skills.supported);
        const listing = await skills.list();
        assert.equal(listing.cacheScope, 'private');
        assert.equal(listing.ttlMs, 0);
        assert.deepEqual(listing.skills.map((entry) => entry.uri), [
            'skill://coordinate-card/SKILL.md',
            'skill://discuss-and-share/SKILL.md',
        ]);
        const verified = [];
        for (const entry of listing.skills) {
            const result = await skills.get(entry.uri);
            assert.deepEqual(result.skill, entry);
            assert.equal(result.cacheScope, 'private');
            assert.equal(result.ttlMs, 0);
            assert(Array.isArray(entry.resources));
            for (const file of entry.resources) {
                const fetched = await skills.read(entry, file.uri);
                assert(fetched.verified);
                assert.equal(fetched.bytes.length, file.size);
                assert.equal(`sha256:${createHash('sha256').update(fetched.bytes).digest('hex')}`, file.digest);
                verified.push(file.uri);
            }
        }
        assert.deepEqual(verified.sort(), [
            'skill://coordinate-card/SKILL.md',
            'skill://coordinate-card/references/workflow.md',
            'skill://discuss-and-share/SKILL.md',
        ]);
        assertStateless(events);
        console.log(`${label} 2026-07-28: discover, tools/read/write, wake ${wake ?? 'stripped'}, resources, and ${verified.length} verified Skill files`);
    } finally {
        await client.close();
    }
}

async function verifyLegacy(endpoint, label) {
    const events = [];
    const transport = new LegacyTransport(new URL(endpoint), {
        fetch: transportFetch(endpoint, events), requestInit: { headers: { authorization } },
    });
    const client = new LegacyClient(info);
    try {
        await client.connect(transport);
        assert(events.some(({ rpc }) => rpc?.method === 'initialize' && rpc.params.protocolVersion === '2025-11-25'));
        assert.deepEqual((await client.listTools()).tools.map(({ name }) => name), ['discover_tools', 'call_read_tool', 'call_write_tool']);
        const result = await client.callTool({ name: 'call_read_tool', arguments: { workspace_id: workspace, tool: 'kanban.list_boards' } });
        assert(Array.isArray(result.structuredContent.items));
        assert.equal((await client.readResource({ uri })).contents[0].uri, uri);
        assertStateless(events);
        console.log(`${label} 2025-11-25: initialize without a session, tools/list, tools/call, resources/read`);
    } finally {
        await client.close();
    }
}

for (const [endpoint, label] of [[core, 'Core'], [gateway, 'Gateway']]) {
    await verifyModern(endpoint, label);
    await verifyLegacy(endpoint, label);
}
