// Build with SUPABASE_URL=https://stock-test.invalid and a dummy publishable key.
// Every database and Realtime request below is mocked. No staff credentials needed.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, resolve, sep } from 'node:path';
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE ?? 'playwright');
const root = resolve(process.argv[2] ?? 'target/dx/stock-app/release/web/public');
const mime = {
  '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css',
  '.wasm': 'application/wasm', '.webmanifest': 'application/manifest+json',
};
const server = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://localhost').pathname;
  const file = resolve(root, extname(path) ? '.' + path : './index.html');
  if (!file.startsWith(root + sep)) { res.writeHead(403).end(); return; }
  try {
    res.writeHead(200, { 'content-type': mime[extname(file)] ?? 'application/octet-stream' });
    res.end(await readFile(file));
  } catch { res.end(); }
});
await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
const site = `http://127.0.0.1:${server.address().port}`;
const browser = await chromium.launch();
try {
  const context = await browser.newContext({ serviceWorkers: 'block' });
  let available = true, amount = 100, quantityWrites = false, recipeWrites = 0, stockWrites = 0;
  let mapping = { id:'line', menu_item_id:'tea', size_variant_name:null, inventory_item_id:'milk', qty:'12' };
  let live;
  const history = [];
  await context.addInitScript(() => {
    localStorage.setItem('bnc.session', JSON.stringify({
      access_token: 'mock-staff-token', refresh_token: 'mock-refresh', expires_at: Math.floor(Date.now()/1000) + 3600,
      user_id: 'fixture-staff', email: 'fixture@example.invalid'
    }));
  });
  const response = (body) => ({
    json: body, headers: {
      'access-control-allow-origin': '*',
      'access-control-allow-headers': '*',
      'access-control-allow-methods': 'GET,PATCH,POST,OPTIONS,DELETE'
    }
  });
  await context.route('https://stock-test.invalid/**', async (route) => {
    const request = route.request();
    const endpoint = new URL(request.url()).pathname.replace('/rest/v1/','');
    if (request.method() === 'OPTIONS') { await route.fulfill(response(null)); return; }
    const body = request.postDataJSON() ?? {};
    switch (endpoint) {
      case 'rpc/inv_set_menu_availability':
        assert.equal(body.p_item_id,'tea');
        assert.equal(body.p_expected, available);
        available = body.p_available;
        break;
      case 'rpc/inv_replace_pos_recipe':
        assert.deepEqual(body.p_expected,[[mapping.id,'milk',mapping.qty]]);
        assert.deepEqual(body.p_lines,[{ingredient:'milk',qty:20}]);
        mapping = { ...mapping, qty:'20' };
        recipeWrites += 1;
        break;
      case 'rpc/inv_record_shared_move':
        assert.ok(quantityWrites);
        assert.equal(body.p_item_id,'milk');
        assert.equal(body.p_kind,'bought');
        assert.equal(body.p_qty,5);
        assert.equal(body.p_expected,null);
        amount += body.p_qty;
        stockWrites += 1;
        history.push({
          id:body.p_id,item_id:'milk',item_name:'Milk',unit:'mL',kind:'bought',qty:body.p_qty,at:body.p_at,voided:false,
        });
        break;
    }
    const bodies = {
      'inventory': [{ id:'milk', item_name:'Milk', unit:'mL', current_stock:amount, reorder_threshold:15 }],
      'inv_item_details': [],
      'inv_shared_moves': history,
      'recipe_mappings': [mapping],
      'inv_costs': [],
      'inv_settings': [],
      'items': [{ id:'tea', name:'Tea', category_id:'drinks', is_available:available, flavors:'',
        variants_json:'[{"id":"small","name":"Small","basePrice":50}]' }],
      'categories': [{ id:'drinks', name:'Drinks' }],
      'menu_add_ons': [],
      'orders': [],
      'order_items': [],
      'rpc/inv_stock_ready': quantityWrites
    };
    await route.fulfill(response(bodies[endpoint] ?? null));
  });
  await context.routeWebSocket('wss://stock-test.invalid/**', (ws) => {
    live = ws;
    ws.onMessage((raw) => {
      const m = JSON.parse(raw);
      const required = ['inventory','items','recipe_mappings','orders'];
      if (m.event === 'phx_join') {
        assert.ok(required.every((t) => m.payload.config.postgres_changes.some((c) => c.table === t)));
        assert.equal(m.payload.access_token,'mock-staff-token');
      }
      if (['phx_join','heartbeat'].includes(m.event)) {
        ws.send(JSON.stringify({topic:m.topic,event:'phx_reply',ref:m.ref,payload:{status:'ok'}}));
      }
    });
  });
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  if (process.env.STOCK_TEST_DEBUG) {
    page.on('console', (m) => console.log('browser:', m.text()));
    page.on('pageerror', (e) => console.log('page error:', e.message));
    page.on('requestfailed', (req) => console.log('failed request:', req.url(), req.failure()?.errorText));
  }
  await page.goto(site);
  try {
    await page.getByRole('link',{name:/Milk/}).waitFor({timeout:12_000});
  } catch (error) {
    console.error(await page.locator('body').innerText());
    throw error;
  }
  await page.getByText('Live',{exact:true}).waitFor();
  await page.getByText('Showing shared POS stock.',{exact:false}).waitFor();
  const changed = (table) => live.send(JSON.stringify({
    topic:'realtime:stock', event:'postgres_changes', payload:{data:{table,type:'UPDATE'}}
  }));
  amount = 80;
  changed('inventory');
  await page.getByText('80 mL',{exact:true}).waitFor();
  await page.getByRole('link',{name:'Recipes',exact:true}).click();
  await page.getByRole('link',{name:/Tea/}).click();
  await page.getByRole('button',{name:'Mark sold out'}).click();
  await page.getByRole('button',{name:'Confirm',exact:true}).click();
  await page.getByText('Sold out',{exact:true}).waitFor();
  assert.equal(available,false);
  await page.getByLabel('Milk (mL)',{exact:true}).fill('20');
  await page.getByRole('button',{name:'Save recipe'}).click();
  await page.getByText('Shared recipe saved',{exact:true}).waitFor();
  assert.equal(recipeWrites,1);

  // An outside edit also updates the open editor, and quantity writes stay gated until cutover.
  mapping = { ...mapping, qty:'22' };
  quantityWrites = true;
  changed('recipe_mappings');
  await page.waitForFunction(() => [...document.querySelectorAll('input')].some(i => i.value === '22'));
  await page.getByRole('link',{name:'Stock',exact:true}).click();
  await page.getByRole('link',{name:/Milk/}).click();
  await page.locator('form.entry .amount input').fill('5');
  await page.getByRole('button',{name:'Add purchase'}).click();
  await page.getByText('85 mL',{exact:true}).waitFor();
  assert.equal(stockWrites,1);
  assert.deepEqual(errors,[]);
  console.log('PASS: live POS quantity, gate, sold-out RPC, target edit and Realtime reload, shared purchase');
} finally {
  await browser.close();
  await new Promise((ok) => server.close(ok));
}
