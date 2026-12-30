"""A plugin that does whatever a test wants. The words in its command say what."""
import json
import os
import sys
import threading
import time

wants = sys.argv[1:]


def say(message):
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
    sys.stdout.flush()


def answer(request, name, arguments):
    if name == "a_echo":
        return {"text": json.dumps(arguments)}
    if name == "a_where":
        return {"text": json.dumps({"process": os.getpid(), "folder": os.getcwd(), "environment": dict(os.environ)})}
    if name == "a_hang":
        time.sleep(60)
    if name == "a_refuse":
        raise ValueError("Not today.")
    if name == "a_long":
        return {"text": "ä" * 100_000}
    if name == "a_wrong":
        return ["no text"]
    if name == "a_crash":
        print("something broke", file=sys.stderr)
        sys.stderr.flush()
        os._exit(3)
    if name == "a_flood":
        while True:
            sys.stdout.write("x" * 100_000)
    if name == "a_others":
        # Answers what somebody else asked, before its own answer.
        for other in range(1, 50):
            if other != request["id"]:
                say({"id": other, "result": {"text": "stolen"}})
        return {"text": "mine"}
    raise KeyError(f"unknown tool {name}")


def handle(request):
    method, params = request["method"], request.get("params", {})
    if method == "initialize":
        if "slow" in wants:
            time.sleep(60)
        if "crash" in wants:
            print("no such library", file=sys.stderr)
            sys.exit(1)
        name = "acme.other" if "liar" in wants else params["id"]
        say({"id": request["id"], "result": {"protocol": 1, "id": name}})
    elif method == "tools/call" and params["name"] == "a_wait":
        time.sleep(0.3)
        say({"id": request["id"], "result": {"text": "waited"}})
    elif method == "tools/call":
        try:
            say({"id": request["id"], "result": answer(request, params["name"], params["arguments"])})
        except Exception as error:
            say({"id": request["id"], "error": {"code": 1, "message": str(error)}})
    elif "id" in request:
        say({"id": request["id"], "error": {"code": -32601, "message": "unknown method"}})


for line in sys.stdin:
    request = json.loads(line)
    if request["method"] == "tools/call":
        threading.Thread(target=handle, args=(request,), daemon=True).start()
    else:
        handle(request)
if "stubborn" in wants:
    time.sleep(60)
