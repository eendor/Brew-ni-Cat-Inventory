-- Do not erase the retry ledger after a cutover. Disable writes instead.
begin;
set local lock_timeout = '2s';
lock table public.inventory in access exclusive mode;
lock table private.inv_stock_cutover in exclusive mode;
do $$
begin
  if exists (select 1 from private.inv_stock_operations) then
    raise exception 'Stock operations exist; disable the cutover gate instead of dropping the ledger';
  end if;
end;
$$;
drop trigger inv_guard_stock_snapshot on public.inventory;
drop function private.inv_guard_stock_snapshot();
drop function public.inv_stock_ready();
drop function public.inv_apply_stock_operation(uuid,text,text,numeric,numeric);
drop table private.inv_stock_operations;
drop table private.inv_stock_cutover;
notify pgrst, 'reload schema';
commit;
