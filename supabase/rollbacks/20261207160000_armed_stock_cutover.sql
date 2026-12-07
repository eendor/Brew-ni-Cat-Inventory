-- Remove automation only; never reopen legacy uploads or alter stock.
begin;
set local lock_timeout = '2s';
drop trigger inv_try_stock_cutover_on_report on private.inv_pos_stock_ready;
drop function private.inv_try_stock_cutover_on_report();
drop function private.inv_finish_armed_stock_cutover();
drop table private.inv_armed_stock_cutover;
commit;
