-- Undoes 20261207120000_inventory_and_costing.sql. This deletes every stock entry, recipe,
-- fixed cost and setting the stock app saved. The POS tables are not touched.

drop function if exists public.inv_save_recipe(jsonb, jsonb);
drop table if exists public.inv_recipe_lines;
drop table if exists public.inv_moves;
drop table if exists public.inv_recipes;
drop table if exists public.inv_costs;
drop table if exists public.inv_settings;
drop table if exists public.inv_items;
