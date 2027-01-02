import json
import re
import sys
import threading
import urllib.error
import urllib.request
from urllib.parse import quote


class Refused(Exception):
    """`kind` tells the hub whether to try again: `later`, `gone` or `refused`."""

    def __init__(self, message, kind="refused"):
        super().__init__(message)
        self.data = {"kind": kind}


def initialize(params):
    return {"protocol": 1, "id": "example.ntfy"}


def send(params):
    topic = params["address"].get("topic", "")
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", topic):
        raise Refused("The topic must have 1 to 64 letters, digits, - and _.")
    content = params["content"]
    # A message that was sent can't be taken back here.
    if content["action"] != "show":
        return {}
    url = f"https://ntfy.sh/{topic}?title={quote(content['title'])}"
    try:
        urllib.request.urlopen(urllib.request.Request(url, content["text"].encode()), timeout=10).close()
    except urllib.error.HTTPError as error:
        is_later = error.code == 429 or error.code >= 500
        raise Refused(f"ntfy.sh answered {error.code}.", "later" if is_later else "refused")
    except OSError as error:
        raise Refused(f"ntfy.sh can't be reached: {error}.", "later")
    return {}


METHODS = {"initialize": initialize, "notifications/send": send}


def answer(request):
    reply = {"jsonrpc": "2.0", "id": request["id"]}
    try:
        if request["method"] in METHODS:
            reply["result"] = METHODS[request["method"]](request.get("params", {}))
        else:
            reply["error"] = {"code": -32601, "message": f"There is no method {request['method']}."}
    except Exception as error:
        reply["error"] = {"code": 1, "message": str(error) or repr(error), "data": getattr(error, "data", None)}
    # One write for the whole line, because several threads answer. Print anything else to sys.stderr.
    sys.stdout.write(json.dumps(reply) + "\n")
    sys.stdout.flush()


# Ends when the hub closes the input.
for line in sys.stdin:
    request = json.loads(line)
    if "id" in request:
        threading.Thread(target=answer, args=(request,), daemon=True).start()
