-- Stock and costing tables for the stock app (this repo). They sit in the shop's shared
-- Supabase project beside the POS tables, which this migration does not change.
-- Only staff accounts (app_metadata.role = 'staff') can read or change them.
-- Rollback: supabase/rollbacks/20261207120000_inventory_and_costing.sql

-- Things kept on the shelf. Amounts are in the item's base unit (g, mL, pc).
create table public.inv_items (
  id uuid primary key,
  name text not null check (btrim(name) <> ''),
  category text not null default '',
  unit text not null default 'pc' check (btrim(unit) <> ''),
  pack_label text not null default '',
  pack_size numeric not null default 1 check (pack_size > 0),
  unit_cost numeric check (unit_cost >= 0),
  low_at numeric check (low_at >= 0),
  use_sales boolean not null default false,
  archived boolean not null default false,
  created_at timestamptz not null default now()
);
create unique index inv_items_name_key on public.inv_items (lower(name));

-- Every change to an item: bought, counted, used or spoiled. Entries are never edited or
-- deleted; a mistake is voided and stays in the history.
create table public.inv_moves (
  id uuid primary key,
  item_id uuid not null references public.inv_items (id),
  kind text not null check (kind in ('bought', 'count', 'used', 'spoiled')),
  qty numeric not null check (qty >= 0 and (qty > 0 or kind = 'count')),
  cost numeric check (cost >= 0),
  note text not null default '',
  at timestamptz not null default now(),
  voided boolean not null default false,
  recorded_at timestamptz not null default now()
);
create index inv_moves_item_at on public.inv_moves (item_id, at);
create index inv_moves_at on public.inv_moves (at desc, id);

-- What one serving uses. A product recipe covers a POS item (all sizes or one, all flavors
-- or one); with no POS item it is a menu idea. An extra is an add-on the POS writes on a line.
create table public.inv_recipes (
  id uuid primary key,
  kind text not null default 'product' check (kind in ('product', 'extra')),
  name text not null default '',
  pos_item_id text,
  size text not null default '',
  flavor text not null default '',
  price numeric check (price >= 0),
  wastage_pct numeric not null default 0 check (wastage_pct >= 0 and wastage_pct < 100),
  archived boolean not null default false,
  created_at timestamptz not null default now()
);
create unique index inv_recipes_product_slot on public.inv_recipes (pos_item_id, size, lower(flavor))
  where kind = 'product' and pos_item_id is not null and not archived;
create unique index inv_recipes_extra_name on public.inv_recipes (lower(name), coalesce(pos_item_id, ''))
  where kind = 'extra' and not archived;
create unique index inv_recipes_idea_name on public.inv_recipes (lower(name))
  where kind = 'product' and pos_item_id is null and not archived;

create table public.inv_recipe_lines (
  recipe_id uuid not null references public.inv_recipes (id) on delete cascade,
  item_id uuid not null references public.inv_items (id),
  qty numeric not null check (qty > 0),
  primary key (recipe_id, item_id)
);
create index inv_recipe_lines_item on public.inv_recipe_lines (item_id);

-- Monthly fixed costs: rent, wages, bills.
create table public.inv_costs (
  id uuid primary key,
  name text not null check (btrim(name) <> ''),
  amount numeric not null default 0 check (amount >= 0),
  sort integer not null default 0,
  created_at timestamptz not null default now()
);

-- One row of shop-wide settings. An empty open_days (0) means "use the calendar".
create table public.inv_settings (
  id integer primary key default 1 check (id = 1),
  vat_registered boolean not null default false,
  sales_tax_pct numeric not null default 0 check (sales_tax_pct between 0 and 50),
  contingency_pct numeric not null default 5 check (contingency_pct between 0 and 100),
  target_margin_pct numeric not null default 65 check (target_margin_pct between 0 and 95),
  open_days integer not null default 26 check (open_days between 0 and 31),
  setup_cost numeric not null default 0 check (setup_cost between 0 and 1000000000)
);
insert into public.inv_settings (id) values (1);

comment on table public.inv_items is 'Stock app: things kept on the shelf.';
comment on table public.inv_moves is 'Stock app: bought, counted, used and spoiled entries. Void, never delete.';
comment on table public.inv_recipes is 'Stock app: what one serving of a menu item, idea or extra uses.';
comment on table public.inv_recipe_lines is 'Stock app: the ingredients of a recipe.';
comment on table public.inv_costs is 'Stock app: monthly fixed costs.';
comment on table public.inv_settings is 'Stock app: tax, buffer, target margin, open days, one-time cost.';

-- Access: staff only. Moves can be added and voided, never edited or deleted. Items are
-- archived, never deleted. Settings has its one row.
alter table public.inv_items enable row level security;
alter table public.inv_moves enable row level security;
alter table public.inv_recipes enable row level security;
alter table public.inv_recipe_lines enable row level security;
alter table public.inv_costs enable row level security;
alter table public.inv_settings enable row level security;

revoke all on public.inv_items, public.inv_moves, public.inv_recipes, public.inv_recipe_lines,
  public.inv_costs, public.inv_settings from public, anon, authenticated;

grant select, insert, update on public.inv_items to authenticated;
grant select, insert on public.inv_moves to authenticated;
grant update (voided) on public.inv_moves to authenticated;
grant select, insert, update, delete on public.inv_recipes to authenticated;
grant select, insert, delete on public.inv_recipe_lines to authenticated;
grant select, insert, update, delete on public.inv_costs to authenticated;
grant select, update on public.inv_settings to authenticated;

create policy staff_full_access on public.inv_items
  for all to authenticated
  using ((select private.is_staff()))
  with check ((select private.is_staff()));

create policy staff_full_access on public.inv_moves
  for all to authenticated
  using ((select private.is_staff()))
  with check ((select private.is_staff()));

create policy staff_full_access on public.inv_recipes
  for all to authenticated
  using ((select private.is_staff()))
  with check ((select private.is_staff()));

create policy staff_full_access on public.inv_recipe_lines
  for all to authenticated
  using ((select private.is_staff()))
  with check ((select private.is_staff()));

create policy staff_full_access on public.inv_costs
  for all to authenticated
  using ((select private.is_staff()))
  with check ((select private.is_staff()));

create policy staff_full_access on public.inv_settings
  for all to authenticated
  using ((select private.is_staff()))
  with check ((select private.is_staff()));

-- Saves a recipe and replaces its ingredient lines in one step. Runs as the caller, so the
-- policies above decide who can use it. Lines naming the same item are added together.
create function public.inv_save_recipe(p_recipe jsonb, p_lines jsonb)
returns void
language plpgsql
security invoker
set search_path = ''
as $$
declare
  saved public.inv_recipes;
begin
  if jsonb_typeof(p_recipe) is distinct from 'object' or jsonb_typeof(p_lines) is distinct from 'array' then
    raise exception 'The recipe could not be read.' using errcode = '22023';
  end if;
  saved := jsonb_populate_record(null::public.inv_recipes, p_recipe);
  if saved.id is null then
    raise exception 'The recipe has no id.' using errcode = '22023';
  end if;

  begin
    insert into public.inv_recipes as r (id, kind, name, pos_item_id, size, flavor, price, wastage_pct, archived)
    values (
      saved.id,
      coalesce(saved.kind, 'product'),
      coalesce(saved.name, ''),
      saved.pos_item_id,
      coalesce(saved.size, ''),
      coalesce(saved.flavor, ''),
      saved.price,
      coalesce(saved.wastage_pct, 0),
      coalesce(saved.archived, false)
    )
    on conflict (id) do update set
      kind = excluded.kind,
      name = excluded.name,
      pos_item_id = excluded.pos_item_id,
      size = excluded.size,
      flavor = excluded.flavor,
      price = excluded.price,
      wastage_pct = excluded.wastage_pct,
      archived = excluded.archived;
  exception when unique_violation then
    if coalesce(saved.kind, 'product') = 'product' and saved.pos_item_id is not null then
      raise exception 'Another device already saved a recipe for this size and flavor. Reload to see it.'
        using errcode = '23505';
    end if;
    raise exception 'There''s already a recipe called %.', saved.name using errcode = '23505';
  end;

  delete from public.inv_recipe_lines where recipe_id = saved.id;

  insert into public.inv_recipe_lines (recipe_id, item_id, qty)
  select saved.id, l.item_id, sum(l.qty)
  from jsonb_to_recordset(p_lines) as l (item_id uuid, qty numeric)
  where l.item_id is not null and l.qty > 0
  group by l.item_id;
end;
$$;

revoke execute on function public.inv_save_recipe(jsonb, jsonb) from public, anon;
grant execute on function public.inv_save_recipe(jsonb, jsonb) to authenticated;
