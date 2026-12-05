// Exercise the generated bundle in a browser, including its own fetch and WebSocket.
const assert = require('node:assert/strict');
const { chromium } = require('playwright-core');

async function probe(origin, expectedVersion) {
  const browser = await chromium.launch({ executablePath: process.env.SYNEX_SMOKE_CHROMIUM });
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(15000);
    const expectedSocket = origin.replace(/^http/, 'ws') + '/ws';
    const hello = page.waitForEvent('websocket', ws => ws.url() === expectedSocket)
      .then(ws => ws.waitForEvent('framereceived', frame => JSON.parse(frame.payload).type === 'hello'));
    const [alerts, helloFrame] = await Promise.all([
      page.waitForResponse(r => r.url() === origin + '/api/alerts?status=active'),
      hello,
      page.goto(origin),
    ]);
    assert.equal(JSON.parse(helloFrame.payload).data.version, expectedVersion);
    assert.equal(alerts.status(), 200);
    assert.ok(Array.isArray((await alerts.json()).alerts));
    const health = await page.evaluate(async () => {
      const response = await fetch('/api/health');
      if (!response.ok) throw new Error('Health check: HTTP ' + response.status);
      return response.json();
    });
    assert.equal(health.status, 'ok');
    assert.equal(health.worker.connected, true);
    const [sessions] = await Promise.all([
      page.waitForResponse(r => r.url() === origin + '/api/ssh/sessions'),
      page.getByRole('button', { name: 'Files', exact: true }).click(),
    ]);
    assert.equal(sessions.status(), 200);
    assert.deepEqual(await sessions.json(), []);
    await page.getByRole('region', { name: 'Files', exact: true })
      .getByRole('button', { name: 'Add new server' }).waitFor();
    console.log('Browser OK:', origin, '/api/health, /api/alerts, /ws hello and Files');
  } finally {
    await browser.close();
  }
}

probe(process.argv[2], process.argv[3]).catch(error => { console.error(error); process.exitCode = 1; });
