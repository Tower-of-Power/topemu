# SPDX-License-Identifier: MPL-2.0
import importlib.util
import io
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("x32_profile", Path(__file__).parents[1] / "x32-profile.py")
x32 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(x32)


def row():
    return dict(identities_sha1={"cart":"a"},warmup_fields=60,fields=8,
                start=100,end=200,ticks=100,pcm_frames=6400,retirements=[10,20],
                final_hash="state",field_hashes=["a","b"],native_media=["MD/MARS/select"],pcm_sha1="pcm")


class ProtocolTests(unittest.TestCase):
    def test_native_mismatch_fails_even_when_final_state_matches(self):
        for key in ("field_hashes","native_media","pcm_sha1","retirements","pcm_frames","ticks"):
            with self.subTest(key=key):
                a,b=row(),row()
                b[key]="different"
                with self.assertRaises(x32.md.ProfileError):
                    x32.equivalent(a,b)

    def test_nine_pairs_keep_digest_order_and_reject_missing_guest_work(self):
        calls=[]
        def fake(binary,name,fields,cpu,directory,**options):
            calls.append((binary,options))
            result=row()
            result.update(instructions=800 if options.get("digest",True) else 720,wall=0.08,
                          structural={"counts":{"pair.grants":1,"pair.waits":1,"master.retired":10,"slave.retired":20,"md.cart_posts":1,"x.outward_posts":1,"sh.return.dormant":1,"master.silent_retired":1,"slave.silent_retired":1}},
                          profile={"buckets":{"Presentation":{"instructions":0}}},restore=[dict(depth=depth,rewind_restore_ns=1,rewind_first_field_ns=2,speculative_reload_ns=3,speculative_first_field_ns=4,speculative_fields_ns=5,speculative_amortized_total_ns_per_field=8) for depth in (1,2,8) for _ in range(9)])
            return result
        with patch.object(x32,"run",side_effect=fake), patch.object(x32.sys,"stderr",io.StringIO()):
            result=x32.campaign("ordinary","counted","synthetic",8,5,"scratch")
        self.assertEqual(len(result["runs"]["ordinary"]),9)
        self.assertEqual(result["digest_price"]["instructions_per_field"],10)
        self.assertEqual(sum(options.get("counted",False) for _,options in calls),10)
        self.assertTrue(all(binary=="counted" for binary,options in calls if options.get("counted")))
        def missing(*args,**kwargs):
            result=fake(*args,**kwargs)
            result["structural"]["counts"]["pair.grants"]=0
            return result
        with patch.object(x32,"run",side_effect=missing),self.assertRaises(x32.md.ProfileError):
            x32.campaign("ordinary","counted","synthetic",8,5,"scratch")


if __name__ == "__main__":
    unittest.main()
