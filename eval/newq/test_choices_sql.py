import json, os, unittest
import choices_sql as C

M = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "marks_choices_odoo.json")))
S = {"stock_picking": dict.fromkeys(["id", "picking_type_id", "state", "date_done"], "int"), "stock_picking_type": dict.fromkeys(["id", "warehouse_id", "code"], "int"),
     "stock_warehouse": dict.fromkeys(["id", "name", "code", "lot_stock_id"], "int"), "stock_move": dict.fromkeys(["id", "product_id", "location_id", "location_dest_id", "quantity"], "int"),
     "stock_location": dict.fromkeys(["id", "usage", "complete_name"], "int"), "sale_order_line": dict.fromkeys(["id", "product_id", "price_subtotal"], "int"),
     "product_product": dict.fromkeys(["id", "product_tmpl_id"], "int"), "product_template": {"id": "int", "name": "jsonb", "type": "text", "categ_id": "int"}}
LINES = " from sale_order_line l join product_product p on p.id = l.product_id join product_template t on t.id = p.product_tmpl_id "


class Notes(unittest.TestCase):
    def names(self, sql):
        return [m["name"] for m in C.unstated(sql, M, S)]

    def test_place(self):
        P = ["place"]
        for want, sql in [
            (P, "select count(*) from stock_picking where state = 'done'"),
            (P, "select count(*) from stock_picking p join stock_picking_type t on t.id = p.picking_type_id where t.code = 'incoming'"),
            (P, "select sum(m.quantity) from stock_move m join stock_location d on m.location_dest_id = d.id where d.usage = 'internal'"),
            (P, "select sum(quantity) from stock_move where location_id in (select id from stock_location where usage = 'internal')"),
            (P, "with m as (select product_id, location_dest_id dst, quantity q from stock_move) select sum(q) from m join stock_location d on d.id = m.dst where d.usage = 'internal'"),
            ([], "with m as (select product_id, location_dest_id dst, quantity q from stock_move) select dst, sum(q) from m group by 1"),
            ([], "select count(*) from stock_picking p join stock_picking_type t on t.id = p.picking_type_id join stock_warehouse w on w.id = t.warehouse_id where w.code = 'SPK'"),
            ([], "select w.name, count(*) from stock_picking p join stock_picking_type t on t.id = p.picking_type_id join stock_warehouse w on w.id = t.warehouse_id group by 1"),
            (P, "select count(*) from stock_picking p join stock_picking_type t on t.id = p.picking_type_id join stock_warehouse w on w.id = t.warehouse_id"),
            ([], "select count(*) from stock_picking where picking_type_id = 3"),
            ([], "select sum(quantity) from stock_move where location_id = 8"),
            ([], "select 1 from sale_order_line"),
        ]:
            self.assertEqual(self.names(sql), want, sql)

    def test_kind(self):
        K = ["kind of product"]
        for want, sql in [
            (K, "select sum(l.price_subtotal)" + LINES), (K, "select t.name->>'en_US', sum(l.price_subtotal)" + LINES + "group by 1"),
            ([], "select sum(l.price_subtotal)" + LINES + "where t.type = 'consu'"), ([], "select t.type, sum(l.price_subtotal)" + LINES + "group by 1"),
            ([], "select sum(l.price_subtotal)" + LINES + "where t.name->>'en_US' = 'Hand Warmers'"),
            ([], "select sum(l.price_subtotal)" + LINES + "where lower(t.name->>'en_US') like '%warmers%'"),
            ([], "with x as (select t.name->>'en_US' as product, l.price_subtotal v" + LINES + ") select sum(v) from x where product in ('A', 'B')"),
            (K, "with x as (select t.name->>'en_US' as product, sum(l.price_subtotal) v" + LINES + "group by 1), y as (select product, rank() over (order by v, product) rk from x) select product from y where rk <= 3"),
            (K, "select sum(l.price_subtotal)" + LINES + "where t.name is not null"),
            ([], "with x as (select t.type, l.price_subtotal v" + LINES + ") select sum(v) filter (where type = 'consu') from x"),
            (K, "with x as (select t.type, l.price_subtotal v" + LINES + ") select sum(v) from x"),
            (K, "select sum(v) from (select l.price_subtotal v" + LINES + "union all select 0) x"),
        ]:
            self.assertEqual(self.names(sql), want, sql)

    def test_text(self):
        self.assertIn("- place: both the distribution center", C.note(C.unstated("select count(*) from stock_picking", M, S)))
        self.assertIsNone(C.note([]))


if __name__ == "__main__":
    unittest.main()
