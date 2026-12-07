-- One stock balance, one menu, and one set of recipe mappings. The previous
-- app's tables remain untouched so that rollout and rollback do not delete records.
begin;
set local lock_timeout = '2s';

create table public.inv_item_details (
  id text primary key references public.inventory(id) on delete cascade,
  category text not null default '',
  pack_label text not null default '',
  pack_size numeric not null default 1 check (pack_size > 0 and pack_size <= 1000000000),
  unit_cost numeric check (unit_cost between 0 and 1000000000),
  archived boolean not null default false
);

-- Retain useful historical names and units even if an ingredient is removed in POS.
create table public.inv_shared_moves (
  id uuid primary key references private.inv_stock_operations(id),
  item_id text not null,
  item_name text not null,
  unit text not null,
  kind text not null check (kind in ('bought', 'count', 'used', 'spoiled')),
  qty numeric not null check (qty >= 0 and (qty > 0 or kind = 'count')),
  cost numeric check (cost between 0 and 1000000000),
  note text not null default '' check (length(note) <= 500),
  at timestamptz not null,
  voided boolean not null default false
);
create index inv_shared_moves_at on public.inv_shared_moves(at desc, id);
alter table public.inv_item_details enable row level security;
alter table public.inv_shared_moves enable row level security;
revoke all on public.inv_item_details, public.inv_shared_moves from public, anon, authenticated;
grant select, insert, update on public.inv_item_details to authenticated;
grant select on public.inv_shared_moves to authenticated;
create policy staff_full_access on public.inv_item_details for all to authenticated
  using ((select private.is_staff())) with check ((select private.is_staff()));
create policy staff_read on public.inv_shared_moves for select to authenticated using ((select private.is_staff()));
alter table public.inv_settings add column wastage_pct numeric not null default 0
  check (wastage_pct >= 0 and wastage_pct < 100);

create table private.inv_catalog_operations (
  id uuid primary key,
  actor uuid not null,
  request jsonb not null
);
revoke all on private.inv_catalog_operations from public, anon, authenticated;

-- The explicit Android catalog commands share the same retry contract as stock
-- operations. Returns false if the first call has already committed.
create function private.inv_begin_catalog_operation(p_id uuid, p_request jsonb)
returns boolean
language plpgsql security invoker set search_path = ''
as $$
declare
  previous private.inv_catalog_operations;
  actor_id uuid := auth.uid();
begin
  if actor_id is null or not private.is_staff() then
    raise exception 'Staff only' using errcode = '42501';
  end if;
  if p_id is null then
    raise exception 'Missing operation ID' using errcode = '22023';
  end if;
  perform pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended('inv-catalog:' || p_id::text, 0));
  select * into previous from private.inv_catalog_operations where id = p_id;
  if found then
    if previous.actor <> actor_id or previous.request is distinct from p_request then
      raise exception 'Operation ID already used' using errcode = 'PT409';
    end if;
    return false;
  end if;
  insert into private.inv_catalog_operations (id, actor, request) values (p_id, actor_id, p_request);
  return true;
end;
$$;
revoke all on function private.inv_begin_catalog_operation(uuid,jsonb) from public, anon, authenticated;

create function public.inv_mutate_ingredient(p_id uuid, p_item_id text, p_action text, p_fields jsonb)
returns void
language plpgsql security definer set search_path = ''
as $$
declare
  label text := btrim(p_fields ->> 'name');
  measure text := btrim(p_fields ->> 'unit');
  warning numeric := (p_fields ->> 'low_at')::numeric;
  initial numeric := coalesce((p_fields ->> 'initial')::numeric, 0);
begin
  if not private.inv_begin_catalog_operation(p_id, jsonb_build_array('ingredient', p_item_id, p_action, p_fields)) then
    return;
  end if;
  if not coalesce((select enabled from private.inv_stock_cutover where singleton for share), false) then
    raise exception 'Shared stock writes are not enabled yet' using errcode = 'PT503';
  end if;
  if nullif(btrim(p_item_id), '') is null or p_action is null or p_action not in ('create','edit','delete') then
    raise exception 'Invalid ingredient action' using errcode = '22023';
  end if;
  if p_action = 'delete' then
    delete from public.inventory where id = p_item_id;
    return;
  end if;
  if label is null or length(label) not between 1 and 150 or measure is null or length(measure) not between 1 and 30
     or warning is null or not (warning between 0 and 1000000000)
     or not (initial between 0 and 1000000000) then
    raise exception 'Invalid ingredient details' using errcode = '22023';
  end if;
  if p_action = 'create' then
    insert into public.inventory(id,item_name,unit,current_stock,reorder_threshold)
      values (p_item_id,label,measure,initial,warning);
  else
    -- Never allow an editor to silently change the unit of already recorded quantities.
    update public.inventory set item_name = label, reorder_threshold = warning
      where id = p_item_id and unit = measure;
    if not found then
      raise exception 'Ingredient was removed or its unit changed. Refresh and try again.' using errcode = 'PT409';
    end if;
  end if;
end;
$$;

create function public.inv_record_shared_move(
  p_id uuid, p_item_id text, p_kind text, p_qty numeric, p_cost numeric,
  p_note text, p_at timestamptz, p_expected numeric default null
)
returns void
language plpgsql security definer set search_path = ''
as $$
declare
  stock_kind text;
  amount numeric;
  ingredient public.inventory;
  existing public.inv_shared_moves;
begin
  if not private.is_staff() then raise exception 'Staff only' using errcode = '42501'; end if;
  if p_kind is null or p_kind not in ('bought','count','used','spoiled')
     or p_qty is null or not (p_qty between 0 and 1000000000)
     or (p_kind <> 'count' and p_qty = 0)
     or (p_cost is not null and (p_kind <> 'bought' or not (p_cost between 0 and 1000000000)))
     or p_note is null or length(p_note) > 500 or p_at is null or not isfinite(p_at) then
    raise exception 'Invalid inventory entry' using errcode = '22023';
  end if;
  stock_kind := case when p_kind = 'count' then 'count' else 'delta' end;
  amount := case when p_kind in ('used','spoiled') then -p_qty else p_qty end;
  -- The stock change and its receipt either both commit or both roll back.
  perform public.inv_apply_stock_operation(p_id, p_item_id, stock_kind, amount, p_expected);
  select * into existing from public.inv_shared_moves where id = p_id;
  if found then
    if (existing.kind, existing.qty, existing.cost, existing.note, existing.at)
      is distinct from (p_kind, p_qty, p_cost, p_note, p_at) then
      raise exception 'Entry ID already used' using errcode = 'PT409';
    end if;
    return;
  end if;
  select * into strict ingredient from public.inventory where id = p_item_id;
  insert into public.inv_shared_moves(id,item_id,item_name,unit,kind,qty,cost,note,at)
    values (p_id,p_item_id,ingredient.item_name,ingredient.unit,p_kind,p_qty,p_cost,p_note,p_at);
end;
$$;

create function public.inv_void_shared_move(p_id uuid)
returns void
language plpgsql security definer set search_path = ''
as $$
declare
  entry public.inv_shared_moves;
  operation private.inv_stock_operations;
begin
  if not private.is_staff() then raise exception 'Staff only' using errcode = '42501'; end if;
  select * into entry from public.inv_shared_moves where id = p_id for update;
  if not found then raise exception 'Entry no longer exists' using errcode = 'PT404'; end if;
  if entry.voided then return; end if;
  if not coalesce((select enabled from private.inv_stock_cutover where singleton for share), false) then
    raise exception 'Shared stock writes are not enabled yet' using errcode = 'PT503';
  end if;
  select * into strict operation from private.inv_stock_operations where id = p_id;
  -- A later count replaces the earlier ledger's effects. Voiding an older
  -- receipt then corrects costing/history without changing the counted amount.
  perform 1 from public.inventory where id = entry.item_id for update;
  if found and operation.delta <> 0 and not exists (
    select 1 from private.inv_stock_operations
    where item_id = entry.item_id and kind = 'count' and sequence > operation.sequence
  ) then
    perform public.inv_apply_stock_operation(gen_random_uuid(), entry.item_id, 'delta', -operation.delta, null);
  end if;
  update public.inv_shared_moves set voided = true where id = p_id;
end;
$$;

-- Explicit menu writes establish ownership only for availability, not name,
-- prices, icons, or other columns in the old tablet's item upsert.
create table private.inv_managed_availability (
  id text primary key references public.items(id) on delete cascade
);
create table private.inv_managed_recipe_targets (
  menu_item_id text references public.items(id) on delete cascade,
  target text not null,
  primary key (menu_item_id,target)
);
revoke all on private.inv_managed_availability, private.inv_managed_recipe_targets from public, anon, authenticated;

create function private.inv_legacy_catalog_upload()
returns boolean
language sql stable set search_path = ''
as $$
  select coalesce(current_setting('request.method', true) = 'POST'
    and not (h ? 'x-client-info')
    and coalesce(h ->> 'prefer', '') ~ '(^|,)[[:space:]]*resolution=merge-duplicates[[:space:]]*(,|$)', false)
  from (select coalesce(nullif(current_setting('request.headers', true), '')::jsonb, '{}'::jsonb) h) request;
$$;
revoke all on function private.inv_legacy_catalog_upload() from public, anon, authenticated;

create function private.inv_guard_menu_availability()
returns trigger
language plpgsql security definer set search_path = ''
as $$
begin
  if private.inv_legacy_catalog_upload() and (
    exists (select 1 from private.inv_managed_availability where id = old.id)
    or coalesce((select enabled from private.inv_stock_cutover where singleton), false)
  ) then
    new.is_available := old.is_available;
  end if;
  return new;
end;
$$;
revoke all on function private.inv_guard_menu_availability() from public, anon, authenticated;
create trigger inv_guard_menu_availability before update of is_available on public.items
  for each row when (new.is_available is distinct from old.is_available) execute function private.inv_guard_menu_availability();

create function public.inv_set_menu_availability(p_id uuid, p_item_id text, p_available boolean, p_expected boolean)
returns void
language plpgsql security definer set search_path = ''
as $$
declare
  available boolean;
begin
  if not private.inv_begin_catalog_operation(p_id, jsonb_build_array('availability',p_item_id,p_available,p_expected)) then
    return;
  end if;
  if p_available is null or p_expected is null then raise exception 'Choose a menu status' using errcode = '22023'; end if;
  select coalesce(is_available, true) into available from public.items where id = p_item_id for update;
  if not found then raise exception 'Menu item no longer exists' using errcode = 'PT404'; end if;
  if available <> p_expected and available <> p_available then
    raise exception 'Availability changed. Refresh the menu and try again.' using errcode = 'PT409';
  end if;
  insert into private.inv_managed_availability values (p_item_id) on conflict do nothing;
  update public.items set is_available = p_available where id = p_item_id and is_available is distinct from p_available;
end;
$$;

create function private.inv_guard_recipe_snapshot()
returns trigger
language plpgsql security definer set search_path = ''
as $$
begin
  if not private.inv_legacy_catalog_upload() then return new; end if;
  if coalesce((select enabled from private.inv_stock_cutover where singleton), false) then return null; end if;
  if exists (
    select 1 from private.inv_managed_recipe_targets
    where menu_item_id = new.menu_item_id and target = coalesce(new.size_variant_name, '')
  ) then return null; end if;
  if tg_op = 'UPDATE' and exists (
    select 1 from private.inv_managed_recipe_targets
    where menu_item_id = old.menu_item_id and target = coalesce(old.size_variant_name, '')
  ) then return null; end if;
  return new;
end;
$$;
revoke all on function private.inv_guard_recipe_snapshot() from public, anon, authenticated;
create trigger inv_guard_recipe_snapshot before insert or update on public.recipe_mappings
  for each row execute function private.inv_guard_recipe_snapshot();

create function public.inv_mutate_recipe_line(p_id uuid, p_action text, p_mapping_id text, p_item_id text,
  p_target text, p_ingredient_id text, p_qty numeric)
returns void
language plpgsql security definer set search_path = '' set lock_timeout = '2s'
as $$
begin
  if not private.inv_begin_catalog_operation(p_id,
      jsonb_build_array('recipe',p_action,p_mapping_id,p_item_id,p_target,p_ingredient_id,p_qty)) then
    return;
  end if;
  if nullif(p_mapping_id, '') is null or p_action is null or p_action not in ('create','delete') then
    raise exception 'Invalid recipe action' using errcode = '22023';
  end if;
  perform 1 from public.items where id = p_item_id for key share;
  if not found then
    if p_action = 'delete' then return; end if;
    raise exception 'Menu item no longer exists' using errcode = 'PT404';
  end if;
  if p_action = 'create' then
    if p_qty is null or not (p_qty > 0 and p_qty <= 1000000000) then
      raise exception 'Invalid recipe amount' using errcode = '22023';
    end if;
    perform 1 from public.inventory where id = p_ingredient_id for key share;
    if not found then raise exception 'Ingredient no longer exists' using errcode = 'PT404'; end if;
  end if;
  lock table public.recipe_mappings in share row exclusive mode;
  if p_action = 'delete' then
    delete from public.recipe_mappings where id = p_mapping_id and menu_item_id = p_item_id
      and size_variant_name is not distinct from p_target;
  else
    insert into public.recipe_mappings(id,menu_item_id,size_variant_name,inventory_item_id,deduction_quantity)
      values (p_mapping_id,p_item_id,p_target,p_ingredient_id,p_qty)
      on conflict (id) do nothing;
  end if;
  insert into private.inv_managed_recipe_targets values (p_item_id,coalesce(p_target,'')) on conflict do nothing;
end;
$$;

-- Optimistic concurrency on the exact rows shown in the editor. Keep existing
-- mapping ids when the ingredient stays; new rows get new POS-compatible ids.
create function public.inv_replace_pos_recipe(p_item_id text, p_target text, p_expected jsonb, p_lines jsonb)
returns void
language plpgsql security definer set search_path = '' set lock_timeout = '2s'
as $$
declare
  actual jsonb;
  line record;
  keep_ids text[] := '{}';
  saved_id text;
begin
  if not private.is_staff() then raise exception 'Staff only' using errcode = '42501'; end if;
  if jsonb_typeof(p_lines) is distinct from 'array' or jsonb_typeof(p_expected) is distinct from 'array'
     or length(p_target) > 300 then raise exception 'Invalid recipe' using errcode = '22023'; end if;
  if jsonb_array_length(p_lines) > 100 then raise exception 'Too many ingredients' using errcode = '22023'; end if;
  perform 1 from public.items where id = p_item_id for key share;
  if not found then raise exception 'Menu item no longer exists' using errcode = 'PT404'; end if;
  for line in select * from jsonb_to_recordset(p_lines) x(ingredient text, qty numeric) order by ingredient collate "C" loop
    if line.qty is null or not (line.qty > 0 and line.qty <= 1000000000) then
      raise exception 'Every ingredient needs an amount above zero' using errcode = '22023';
    end if;
    perform 1 from public.inventory where id = line.ingredient for key share;
    if not found then raise exception 'An ingredient no longer exists' using errcode = 'PT404'; end if;
  end loop;
  lock table public.recipe_mappings in share row exclusive mode;
  select coalesce(jsonb_agg(jsonb_build_array(id, inventory_item_id, deduction_quantity::text)
                     order by id collate "C"), '[]'::jsonb) into actual
  from public.recipe_mappings where menu_item_id = p_item_id and size_variant_name is not distinct from p_target;
  if actual is distinct from p_expected then
    raise exception 'Someone changed this recipe. Reload it and review your amounts.' using errcode = 'PT409';
  end if;
  for line in select ingredient, sum(qty) as qty from jsonb_to_recordset(p_lines) x(ingredient text, qty numeric) group by ingredient loop
    if line.qty > 1000000000 then raise exception 'Recipe amount is too large' using errcode = '22023'; end if;
    select id into saved_id from public.recipe_mappings
      where menu_item_id = p_item_id and size_variant_name is not distinct from p_target and inventory_item_id = line.ingredient
      order by id collate "C" limit 1;
    if not found then
      saved_id := gen_random_uuid()::text;
      insert into public.recipe_mappings(id,menu_item_id,size_variant_name,inventory_item_id,deduction_quantity)
        values (saved_id,p_item_id,p_target,line.ingredient,line.qty);
    else
      update public.recipe_mappings set deduction_quantity = line.qty
        where id = saved_id and deduction_quantity is distinct from line.qty;
    end if;
    keep_ids := array_append(keep_ids, saved_id);
  end loop;
  delete from public.recipe_mappings
    where menu_item_id = p_item_id and size_variant_name is not distinct from p_target and not (id = any(keep_ids));
  insert into private.inv_managed_recipe_targets values (p_item_id,coalesce(p_target,'')) on conflict do nothing;
end;
$$;

revoke all on function public.inv_mutate_ingredient(uuid,text,text,jsonb),
  public.inv_record_shared_move(uuid,text,text,numeric,numeric,text,timestamptz,numeric),
  public.inv_void_shared_move(uuid), public.inv_set_menu_availability(uuid,text,boolean,boolean),
  public.inv_mutate_recipe_line(uuid,text,text,text,text,text,numeric),
  public.inv_replace_pos_recipe(text,text,jsonb,jsonb) from public, anon, authenticated;
grant execute on function public.inv_mutate_ingredient(uuid,text,text,jsonb),
  public.inv_record_shared_move(uuid,text,text,numeric,numeric,text,timestamptz,numeric),
  public.inv_void_shared_move(uuid), public.inv_set_menu_availability(uuid,text,boolean,boolean),
  public.inv_mutate_recipe_line(uuid,text,text,text,text,text,numeric),
  public.inv_replace_pos_recipe(text,text,jsonb,jsonb) to authenticated;

-- Remember which tables this migration added, so rollback leaves unrelated
-- subscriptions alone. Never add the private ledgers to Realtime.
create table private.inv_publication_additions (table_name text primary key);
revoke all on private.inv_publication_additions from public, anon, authenticated;
do $$
declare
  t text;
begin
  if exists (select 1 from pg_publication where pubname = 'supabase_realtime') then
    foreach t in array array['recipe_mappings','inv_item_details','inv_shared_moves','inv_costs','inv_settings','menu_add_ons']
    loop
      if not exists (
        select 1 from pg_publication_tables where pubname = 'supabase_realtime' and schemaname = 'public' and tablename = t
      ) then
        execute format('alter publication supabase_realtime add table public.%I', t);
        insert into private.inv_publication_additions values (t);
      end if;
    end loop;
  end if;
end;
$$;
notify pgrst, 'reload schema';
commit;
