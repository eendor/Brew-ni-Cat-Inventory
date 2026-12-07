-- Stage the explicit stock protocol without changing any existing POS writer.
-- Leave the gate closed until every Android terminal has stopped uploading stock snapshots.
begin;
set local lock_timeout = '2s';
create table private.inv_stock_cutover (
  singleton boolean primary key default true check (singleton),
  enabled boolean not null default false
);
insert into private.inv_stock_cutover default values;
create table private.inv_stock_operations (
  id uuid primary key,
  sequence bigint generated always as identity unique,
  item_id text not null,
  actor uuid not null,
  kind text not null check (kind in ('delta', 'count')),
  amount numeric not null,
  expected numeric,
  balance numeric not null,
  delta numeric not null,
  recorded_at timestamptz not null default now()
);
revoke all on private.inv_stock_cutover, private.inv_stock_operations from public, anon, authenticated;

-- Once cut over, a delayed legacy catalog upsert must not overwrite stock. Browser
-- PATCH adjustments and stock RPCs do not use the snapshot-upsert preference.
create function private.inv_guard_stock_snapshot()
returns trigger
language plpgsql security definer set search_path = ''
as $$
declare
  headers jsonb := coalesce(nullif(current_setting('request.headers', true), '')::jsonb, '{}'::jsonb);
begin
  if current_setting('request.method', true) = 'POST'
     and not (headers ? 'x-client-info')
     and coalesce(headers ->> 'prefer', '') ~ '(^|,)[[:space:]]*resolution=merge-duplicates[[:space:]]*(,|$)'
     and coalesce((select enabled from private.inv_stock_cutover where singleton for share), false) then
    if tg_op = 'INSERT' then return null; end if;
    new.current_stock := old.current_stock;
  end if;
  return new;
end;
$$;
revoke all on function private.inv_guard_stock_snapshot() from public, anon, authenticated;
create trigger inv_guard_stock_snapshot
before insert or update of current_stock on public.inventory
for each row
execute function private.inv_guard_stock_snapshot();

create function public.inv_apply_stock_operation(
  p_id uuid, p_item_id text, p_kind text, p_amount numeric, p_expected numeric default null
)
returns numeric
language plpgsql security definer set search_path = ''
as $$
declare
  previous private.inv_stock_operations;
  stock numeric;
  next_stock numeric;
  actor_id uuid := auth.uid();
begin
  if actor_id is null or not private.is_staff() then
    raise exception 'Staff only' using errcode = '42501';
  end if;
  if p_id is null or nullif(btrim(p_item_id), '') is null
     or p_kind is null or p_kind not in ('delta', 'count')
     or p_amount is null or not (abs(p_amount) <= 1000000000)
     or (p_kind = 'delta' and p_expected is not null)
     or (p_kind = 'count' and (p_amount < 0 or p_expected is null or not (abs(p_expected) <= 1000000000))) then
    raise exception 'Invalid stock operation' using errcode = '22023';
  end if;

  -- Serialize retries of an operation before taking the ingredient row lock.
  perform pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended('inv-stock:' || p_id::text, 0));
  select * into previous from private.inv_stock_operations where id = p_id;
  if found then
    if previous.actor <> actor_id or previous.item_id <> p_item_id or previous.kind <> p_kind
       or previous.amount <> p_amount or previous.expected is distinct from p_expected then
      raise exception 'Operation ID already used' using errcode = 'PT409';
    end if;
    return previous.balance;
  end if;

  if not coalesce((select enabled from private.inv_stock_cutover where singleton for share), false) then
    raise exception 'Shared stock writes are not enabled yet' using errcode = 'PT503';
  end if;
  select current_stock into stock from public.inventory where id = p_item_id for update;
  if not found then
    raise exception 'Ingredient no longer exists' using errcode = 'PT404';
  end if;
  if p_kind = 'count' and abs(stock - p_expected) > 0.000000001 then
    raise exception 'Stock changed since the count. Refresh and verify it before saving.' using errcode = 'PT409';
  end if;
  next_stock := case when p_kind = 'count' then p_amount else stock + p_amount end;
  update public.inventory set current_stock = next_stock where id = p_item_id;
  insert into private.inv_stock_operations (id, item_id, actor, kind, amount, expected, balance, delta)
    values (p_id, p_item_id, actor_id, p_kind, p_amount, p_expected, next_stock, next_stock - stock);
  return next_stock;
end;
$$;

create function public.inv_stock_ready()
returns boolean
language sql stable security definer set search_path = ''
as $$
  select private.is_staff() and coalesce(
    (select enabled from private.inv_stock_cutover where singleton), false
  );
$$;
revoke all on function public.inv_stock_ready() from public, anon, authenticated;
grant execute on function public.inv_stock_ready() to authenticated;

create index inv_stock_operations_item_sequence on private.inv_stock_operations (item_id, sequence);
revoke execute on function public.inv_apply_stock_operation(uuid,text,text,numeric,numeric) from public, anon, authenticated;
grant execute on function public.inv_apply_stock_operation(uuid,text,text,numeric,numeric) to authenticated;
notify pgrst, 'reload schema';
commit;
