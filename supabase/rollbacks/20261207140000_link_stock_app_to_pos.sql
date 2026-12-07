-- Only use before staff have written shared data. Afterwards, roll the app
-- forward or disable quantity writes and keep the receipt/operation ledger.
begin;
set local lock_timeout = '2s';
lock table public.items, public.recipe_mappings, public.inv_item_details, public.inv_shared_moves in access exclusive mode;
do $$
declare
  t text;
begin
  if exists (select 1 from public.inv_shared_moves)
    or exists (select 1 from public.inv_item_details)
    or exists (select 1 from private.inv_catalog_operations)
    or exists (select 1 from private.inv_managed_recipe_targets)
    or exists (select 1 from public.inv_settings where wastage_pct <> 0)
  then
    raise exception 'Shared data already exists; keep it and roll forward instead.';
  end if;
  if exists (select 1 from pg_publication where pubname = 'supabase_realtime') then
    for t in select table_name from private.inv_publication_additions loop
      if exists (
        select 1 from pg_publication_tables where pubname = 'supabase_realtime' and schemaname = 'public' and tablename = t
      ) then
        execute format('alter publication supabase_realtime drop table public.%I',t);
      end if;
    end loop;
  end if;
end;
$$;
drop trigger inv_guard_recipe_snapshot on public.recipe_mappings;
drop trigger inv_guard_menu_availability on public.items;
drop function private.inv_guard_recipe_snapshot();
drop function private.inv_guard_menu_availability();
drop function private.inv_legacy_catalog_upload();
drop function public.inv_replace_pos_recipe(text,text,jsonb,jsonb);
drop function public.inv_mutate_recipe_line(uuid,text,text,text,text,text,numeric);
drop function public.inv_set_menu_availability(uuid,text,boolean,boolean);
drop function public.inv_void_shared_move(uuid);
drop function public.inv_record_shared_move(uuid,text,text,numeric,numeric,text,timestamptz,numeric);
drop function public.inv_mutate_ingredient(uuid,text,text,jsonb);
drop function private.inv_begin_catalog_operation(uuid,jsonb);
drop table private.inv_managed_recipe_targets, private.inv_managed_availability, private.inv_catalog_operations,
  private.inv_publication_additions;
drop table public.inv_shared_moves, public.inv_item_details;
alter table public.inv_settings drop column wastage_pct;
notify pgrst, 'reload schema';
commit;
