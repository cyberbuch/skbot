#!/usr/bin/env python3
"""Mock Tremol ZFPLabServer (DirectAPI over HTTP) for development without hardware.

Emulates the subset of commands used by SK POS and logs every command to
mock_zfp.log so the fiscal flow can be verified end-to-end.

Run: python3 scripts/mock_zfp_server.py   (listens on 127.0.0.1:4444)
"""
import datetime
import itertools
import os
import re
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import unquote, urlparse

COUNTER = itertools.count(1)
LOG = open("mock_zfp.log", "a", encoding="utf-8")


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        path = unquote(urlparse(self.path).path).lstrip("/")
        LOG.write(f"{datetime.datetime.now().isoformat()} {path}\n")
        LOG.flush()

        m = re.match(r"(\w+)\((.*)\)$", path)
        cmd = m.group(1) if m else path

        if cmd == "ReadStatus":
            body = (
                '<Res Code="0"><Status><Ready>1</Ready><PaperNearEnd>0</PaperNearEnd>'
                '<FiscalReceiptOpen>0</FiscalReceiptOpen></Status><Message>OK</Message></Res>'
            )
        elif cmd == "CloseReceipt":
            n = next(COUNTER)
            body = f'<Res Code="0"><RcpNum>{n}</RcpNum><Message>OK</Message></Res>'
        elif cmd == "PrintDailyReport":
            body = '<Res Code="0"><Message>Daily report printed</Message></Res>'
        elif cmd in ("OpenReceipt", "OpenStornoReceipt", "OpenInvoiceWithFreeCustomerData",
                     "SellPLUwithSpecifiedVAT", "Payment", "CancelReceipt",
                     "ReceivedOnAccount_PaidOut"):
            body = '<Res Code="0"><Message>OK</Message></Res>'
        else:
            body = f'<Res Code="19"><Message>Unknown command: {cmd}</Message></Res>'

        data = body.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "text/xml; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    bind = os.environ.get("MOCK_BIND", "127.0.0.1")
    print(f"Mock ZFPLabServer listening on http://{bind}:4444")
    HTTPServer((bind, 4444), Handler).serve_forever()
