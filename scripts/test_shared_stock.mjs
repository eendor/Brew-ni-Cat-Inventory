// Run with PGLITE_MODULE pointing to a local or CI-installed @electric-sql/pglite entrypoint.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const { PGlite } = await import(process.env.PGLITE_MODULE ?? '@electric-sql/pglite');
const db = new PGlite();
const sql = (s, params) => db.query(s, params);
const load = (folder, name) => readFileSync(new URL(`../supabase/${folder}/${name}.sql`, import.meta.url), 'utf8');
const protocol = '20261207130000_shared_stock_operations';
const shared = '20261207140000_link_stock_app_to_pos';
const readiness = '20261207150000_pos_stock_cutover_readiness';
const armed = '20261207160000_armed_stock_cutover';
const uuid = (n) => `00000000-0000-4000-8000-${n.toString().padStart(12,'0')}`;
const amount = async (id = 'milk') => Number((await sql('select current_stock from inventory where id=$1',[id])).rows[0]?.current_stock);
async function legacy(statement) {
  await db.exec(`begin; select set_config('request.method','POST',true);
    select set_config('request.headers','{"prefer":"return=minimal, resolution=merge-duplicates"}',true);
    ${statement}; commit;`);
}
const operation = (id, kind, qty, expected = null) =>
  sql('select inv_apply_stock_operation($1,$2,$3,$4,$5) as balance', [uuid(id),'milk',kind,qty,expected]);
const soldOut = () => sql('select inv_set_menu_availability($1,$2,false,true)',[uuid(20),'tea']);
const recipe = (expected, lines) => sql('select inv_replace_pos_recipe($1,null,$2,$3)',
  ['tea',JSON.stringify(expected),JSON.stringify(lines)]);
const receipt = () => sql(`select inv_record_shared_move($1,'milk','bought',10,50,'Delivery','2026-12-07T05:00:00Z',null)`,[uuid(50)]);
const voidReceipt = () => sql('select inv_void_shared_move($1)',[uuid(50)]);
const sku = (id, action, fields) => sql('select inv_mutate_ingredient($1,$2,$3,$4)',[uuid(id),'cups',action,JSON.stringify(fields)]);

try {
  await db.exec(`
    create role anon; create role authenticated; create schema private; create schema auth;
    create function auth.uid() returns uuid language sql as
      'select nullif(current_setting(''test.actor'', true), '''')::uuid';
    create function private.is_staff() returns boolean language sql as
      'select coalesce(current_setting(''test.staff'', true) = ''yes'', false)';
    grant usage on schema private, auth to authenticated;
    create table inventory(id text primary key,item_name text not null,unit text not null,
      current_stock numeric not null default 0,reorder_threshold numeric not null default 0);
    create table items(id text primary key, name text not null,is_available boolean default true);
    create table recipe_mappings(id text primary key,menu_item_id text references items on delete cascade,
      size_variant_name text, inventory_item_id text references inventory on delete cascade,deduction_quantity numeric not null);
    create table menu_add_ons(id text primary key);
    create publication supabase_realtime for table inventory, items;
    insert into inventory values ('milk','Milk','mL',100,20),('tea-leaves','Tea leaves','g',50,5);
    insert into items values ('tea','Tea',true),('toast','Toast',true);
    insert into recipe_mappings values ('legacy','tea',null,'milk',4);
    `);
  await db.exec(load('migrations','20261207120000_inventory_and_costing'));
  await db.exec(load('migrations',protocol));
  await db.exec(load('migrations',shared));
  await db.exec(load('migrations',readiness));
  await db.exec(load('migrations',armed));
  await db.exec(load('rollbacks',armed));
  await db.exec(load('rollbacks',readiness));
  await db.exec(load('rollbacks',shared));
  await db.exec(load('rollbacks',protocol));
  assert.equal((await sql("select count(*)::int as n from pg_publication_tables where pubname='supabase_realtime'")).rows[0].n,2);
  await db.exec(load('migrations',protocol));
  await db.exec(load('migrations',shared));
  await db.exec(load('migrations',readiness));
  await db.exec(load('migrations',armed));

  await db.exec(`set test.actor='${uuid(98)}'; set test.staff='no'; set role authenticated`);
  assert.deepEqual((await sql('select * from inv_item_details')).rows,[]);
  await assert.rejects(soldOut,{code:'42501'});
  await assert.rejects(()=>sql("select inv_report_pos_stock_ready('test-device',10154,3,2)"),{code:'42501'});
  await assert.rejects(()=>operation(1,'delta',-4),{code:'42501'});
  await db.exec('reset role; set role anon');
  await assert.rejects(()=>sql('select * from inv_shared_moves'),{code:'42501'});
  await assert.rejects(()=>sql('select inv_stock_ready()'),{code:'42501'});
  await db.exec(`reset role; set test.staff='yes'; set role authenticated`);
  await assert.rejects(()=>operation(1,'delta',-4),{code:'PT503'});
  await sql("select inv_report_pos_stock_ready('test-device',10154,3,2)");
  await sql("select inv_report_pos_stock_ready('test-device',10154,4,1)");
  await db.exec('reset role');
  const readinessRows = (await sql("select device_hash, build, queued, differing_quantities from private.inv_pos_stock_ready")).rows;
  assert.equal(readinessRows.length,1);
  assert.notEqual(readinessRows[0].device_hash,'test-device');
  assert.equal(readinessRows[0].queued,4);
  assert.equal((await sql('select enabled from private.inv_stock_cutover')).rows[0].enabled,false);
  await legacy("update inventory set current_stock=98 where id='milk'");
  assert.equal(await amount(),98,'staging leaves current POS quantity writes alone');

  await db.exec('set role authenticated');
  await soldOut();
  await soldOut();
  await recipe([['legacy','milk','4']],[{ingredient:'milk',qty:8},{ingredient:'tea-leaves',qty:2}]);
  await assert.rejects(()=>recipe([['legacy','milk','4']],[]),{code:'PT409'});
  await db.exec('reset role');
  await legacy(`update items set is_available=true,name='Tea Rename' where id='tea';
    update items set is_available=false where id='toast';
    insert into recipe_mappings values ('legacy','tea',null,'milk',4) on conflict (id)
      do update set deduction_quantity=excluded.deduction_quantity;`);
  assert.deepEqual((await sql("select name,is_available from items order by id")).rows,
    [{name:'Tea Rename',is_available:false},{name:'Toast',is_available:false}]);
  assert.equal(Number((await sql("select deduction_quantity as n from recipe_mappings where id='legacy'")).rows[0].n),8);
  await db.exec("update items set is_available=true where id='tea'");
  assert.equal((await sql("select is_available from items where id='tea'")).rows[0].is_available,true,'explicit edits still work');

  const gate = async () => (await sql('select enabled from private.inv_stock_cutover')).rows[0].enabled;
  await db.exec(`insert into private.inv_armed_stock_cutover (required_build,required_devices,release_at)
    values (10154, array[md5('inventory-cutover:test-device'),md5('inventory-cutover:shop-fixture')],now()-interval '1 minute');
    set role authenticated;`);
  await assert.rejects(()=>sql('select private.inv_finish_armed_stock_cutover()'),{code:'42501'});
  await sql("select inv_report_pos_stock_ready('test-device',10154,0,0)");
  await sql("select inv_report_pos_stock_ready('unknown-device',10154,0,0)");
  await sql("select inv_report_pos_stock_ready('shop-fixture',10154,0,2)");
  await db.exec('reset role');
  assert.equal(await gate(),false,'an unrelated terminal or a mismatched till cannot open writes');
  await db.exec('set role authenticated');
  await sql("select inv_report_pos_stock_ready('shop-fixture',10154,1,0)");
  await db.exec('reset role');
  assert.equal(await gate(),false,'pending edits need review before cutover');
  await db.exec('set role authenticated');
  await sql("select inv_report_pos_stock_ready('shop-fixture',10154,0,0)");
  await db.exec('reset role');
  assert.equal(await gate(),true,'only both clean expected devices open stock writes');
  await db.exec("update private.inv_stock_cutover set enabled=false; set role authenticated;");
  await sql("select inv_report_pos_stock_ready('shop-fixture',10154,0,0)");
  await db.exec('reset role');
  assert.equal(await gate(),false,'a completed cutover cannot be re-opened by a later report');
  await db.exec('update private.inv_stock_cutover set enabled=true; set role authenticated');
  assert.equal(Number((await operation(1,'delta',-4)).rows[0].balance),94);
  await operation(2,'delta',-7);
  assert.equal(Number((await operation(1,'delta',-4)).rows[0].balance),94,'retry returns original result');
  await assert.rejects(()=>operation(1,'delta',-5),{code:'PT409'});
  await assert.rejects(()=>operation(3,'count',80,94),{code:'PT409'});
  await db.exec('reset role');
  assert.equal(await amount(),87,'two independent sales applied once');
  await legacy("update inventory set current_stock=112 where id='milk'");
  assert.equal(await amount(),87,'late legacy snapshot cannot replace canonical quantity');
  await db.exec('set role authenticated');
  await sku(10,'create',{name:'Cups',unit:'pc',low_at:5,initial:30});
  await sku(10,'create',{name:'Cups',unit:'pc',low_at:5,initial:30});
  await assert.rejects(()=>sku(11,'edit',{name:'Cups',unit:'box',low_at:5}), {code:'PT409'});
  await receipt();
  await receipt();
  await operation(4,'count',82,97);
  await voidReceipt();
  await voidReceipt();
  await db.exec('reset role');
  assert.equal(await amount('cups'),30);
  assert.equal(await amount(),82,'void of earlier purchase respects later count');
  assert.equal((await sql("select count(*)::int as n from inv_shared_moves where voided")).rows[0].n,1);
  await assert.rejects(()=>db.exec(load('rollbacks',shared)),{code:'P0001'});
  await db.exec('rollback;');
  console.log('PASS: staging and rollback, one-time verified cutover, RLS/RPC authorization, two sales and retry, stale count, receipts and void, legacy catalog protection, recipe conflicts');
} finally {
  await db.close();
}
