"""Run unchanged native fixtures in new evidence destinations with an explicit binary."""
import argparse
import importlib
from pathlib import Path


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('scenario', choices=['mixed','scoped','retained'])
    p.add_argument('--bin',required=True,type=Path);p.add_argument('--evidence',required=True,type=Path)
    a=p.parse_args()
    name={'mixed':'expression_memo_v86','scoped':'scoped_derived_v85','retained':'retained_views_v92'}[a.scenario]
    module=importlib.import_module(name)
    module.BIN=a.bin.resolve();module.DEST=a.evidence.resolve()
    module.main()
if __name__=='__main__':main()
