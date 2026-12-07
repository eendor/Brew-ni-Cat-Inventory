-- Optional: remove readiness observations only. Does not touch quantities or the cutover gate.
begin;
set local lock_timeout = '2s';
drop function public.inv_report_pos_stock_ready(text,integer,integer,integer);
drop table private.inv_pos_stock_ready;
notify pgrst, 'reload schema';
commit;
