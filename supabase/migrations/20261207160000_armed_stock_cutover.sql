-- An operator may arm one cutover for a known fleet. Public staff RPCs can
-- report readiness, but cannot choose the devices, enable writes directly,
-- or re-arm a consumed cutover. This schema change does not arm anything.
begin;
set local lock_timeout = '2s';

create table private.inv_armed_stock_cutover (
  singleton boolean primary key default true check (singleton),
  required_build integer not null check (required_build >= 10154),
  required_devices text[] not null check (cardinality(required_devices) >= 1),
  release_at timestamptz not null,
  armed_at timestamptz not null default clock_timestamp(),
  activated_at timestamptz
);
revoke all on private.inv_armed_stock_cutover from public, anon, authenticated;

create function private.inv_finish_armed_stock_cutover()
returns boolean
language plpgsql security definer set search_path = ''
as $$
declare
  rollout private.inv_armed_stock_cutover;
begin
  select * into rollout from private.inv_armed_stock_cutover
    where singleton and activated_at is null for update;
  if not found then return false; end if;

  -- A still-unsent edit or an unmatched amount is not proof of readiness.
  if exists (
    select 1 from unnest(rollout.required_devices) as expected(device_hash)
    where not exists (
      select 1 from private.inv_pos_stock_ready r
      where r.device_hash = expected.device_hash
        and r.build >= rollout.required_build and r.checked_at >= rollout.release_at
        and r.queued = 0 and r.differing_quantities = 0
    )
  ) then return false; end if;

  update private.inv_stock_cutover set enabled = true where singleton and not enabled;
  update private.inv_armed_stock_cutover set activated_at = clock_timestamp() where singleton;
  return true;
end;
$$;
revoke all on function private.inv_finish_armed_stock_cutover() from public, anon, authenticated;

create function private.inv_try_stock_cutover_on_report()
returns trigger
language plpgsql security definer set search_path = ''
as $$
begin
  if exists (
    select 1 from private.inv_armed_stock_cutover
    where singleton and activated_at is null and new.device_hash = any(required_devices)
  ) then
    perform private.inv_finish_armed_stock_cutover();
  end if;
  return new;
end;
$$;
revoke all on function private.inv_try_stock_cutover_on_report() from public, anon, authenticated;
create trigger inv_try_stock_cutover_on_report
after insert or update on private.inv_pos_stock_ready
for each row execute function private.inv_try_stock_cutover_on_report();

commit;
