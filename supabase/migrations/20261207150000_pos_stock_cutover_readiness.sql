-- Deployment verification only. This never enables stock writes. No user names,
-- raw device IDs, stock contents or tokens are stored in the readiness table.
begin;
set local lock_timeout = '2s';
create table private.inv_pos_stock_ready (
  device_hash text primary key,
  build integer not null check (build > 0),
  queued integer not null check (queued >= 0),
  differing_quantities integer not null check (differing_quantities >= 0),
  checked_at timestamptz not null
);
revoke all on private.inv_pos_stock_ready from public, anon, authenticated;
create function public.inv_report_pos_stock_ready(
  p_device_id text, p_build integer, p_queued integer, p_differing_quantities integer
)
returns void
language plpgsql security definer set search_path = ''
as $$
begin
  if auth.uid() is null or not private.is_staff() then
    raise exception 'Staff only' using errcode = '42501';
  end if;
  if p_device_id is null or length(btrim(p_device_id)) not between 1 and 128
    or p_build is null or p_build < 10154 or p_queued is null or p_queued < 0
    or p_differing_quantities is null or p_differing_quantities < 0 then
    raise exception 'Invalid stock readiness report' using errcode = '22023';
  end if;
  insert into private.inv_pos_stock_ready values
    (md5('inventory-cutover:' || btrim(p_device_id)), p_build, p_queued, p_differing_quantities, clock_timestamp())
  on conflict (device_hash) do update set
    build = excluded.build,
    queued = excluded.queued,
    differing_quantities = excluded.differing_quantities,
    checked_at = excluded.checked_at;
end;
$$;
revoke all on function public.inv_report_pos_stock_ready(text,integer,integer,integer) from public, anon, authenticated;
grant execute on function public.inv_report_pos_stock_ready(text,integer,integer,integer) to authenticated;
notify pgrst, 'reload schema';
commit;
