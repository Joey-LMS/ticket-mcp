"""Transactional integration test. All writes are rolled back."""

import unittest

from tickets import change, create, cursor, detail, listing


class TicketTest(unittest.TestCase):
    def test_lifecycle(self):
        class Rollback(Exception):
            pass

        with self.assertRaises(Rollback), cursor() as c:
            r = create(c, "test", "临时流程测试", ["A"])

            def apply(method, **data):
                nonlocal r
                args = dict(agent=r["agent"], version=r["version"], id=r["id"])
                r = change(c, method, {**args, **data})

            with self.assertRaisesRegex(ValueError, "未完成"):
                apply("ticket_finish", summary="premature")
            with self.assertRaisesRegex(ValueError, "所属"):
                apply("ticket_add", agent="another", title="x")
            apply("ticket_add", title="B")
            with self.assertRaisesRegex(ValueError, "版本"):
                apply("ticket_add", version=1, title="duplicate")
            apply("ticket_update", task=1, state="blocked", note="等数据")
            self.assertEqual(r["state"], "blocked")
            for n in (1, 2):
                apply("ticket_update", task=n, state="done", note="ok")
            apply("ticket_finish", summary="已核对")
            self.assertEqual(r["state"], "delivered")
            with self.assertRaisesRegex(ValueError, "已交付"):
                apply("ticket_add", title="invalid")
            self.assertEqual(len(detail(c, r["id"])["events"]), 6)
            self.assertEqual(
                listing(c, query="TK-%04d" % r["id"])["rows"][0]["id"], r["id"]
            )
            with self.assertRaisesRegex(ValueError, "已交付"):
                apply("ticket_cancel", reason="重复")
            r = create(c, "test", "取消测试", ["A", "B"])
            with self.assertRaises(ValueError):
                apply("ticket_cancel", reason=" ")
            apply("ticket_update", task=1, state="cancelled", note="范围调整")
            self.assertEqual((r["total"], r["cancelled_count"]), (1, 1))
            with self.assertRaises(ValueError):
                apply("ticket_update", task=1, state="done", note="恢复")
            with self.assertRaises(ValueError):
                apply("ticket_update", task=2, state="cancelled", note="最后一项")
            apply("ticket_update", task=2, state="done", note="完成")
            apply("ticket_finish", summary="其余工作完成")
            r = create(c, "test", "整单测试", ["A"])
            apply("ticket_cancel", reason="重复工单")
            self.assertEqual(r["state"], "cancelled")
            self.assertIsNone(r["delivery"])
            self.assertEqual(detail(c, r["id"])["events"][0]["note"], "重复工单")
            for status, n in [("active", 0), ("delivered", 0), ("cancelled", 1)]:
                result = listing(c, status=status, query=f"TK-{r['id']}", preview=True)
                self.assertEqual(result["stats"]["n"], n)
                if n:
                    self.assertEqual(result["rows"][0]["headline"], "重复工单")
            with self.assertRaisesRegex(ValueError, "已废弃"):
                apply("ticket_add", title="x")
            raise Rollback


if __name__ == "__main__":
    unittest.main()
