"""The few inputs the port refuses by design, where the source would fill memory or needs numbers of any size.

They are told from the input alone: an answer of "limit" to anything else is a miss. deviations.md lists the limits.
"""
import json, re

NUMBER = 1 << 127


def _numbers(value):
    if isinstance(value, dict):
        if set(value) == {"i"}: yield abs(int(value["i"]))
        elif set(value) == {"f"}:
            number = abs(float(value["f"]))
            if number < float("inf"): yield number
        else:
            for v in value.values(): yield from _numbers(v)
    elif isinstance(value, list):
        for v in value: yield from _numbers(v)


def beyond(request):
    """Whether this input goes past a stated limit."""
    if any(n >= 1.7e38 for n in _numbers(request)): return True
    text = request.get("text")
    if text is None: return False
    if any(len(digits) > 31 for digits in re.findall(r"\w+", text)): return True
    # Copying another setting's value lists every value a setting can have.
    if re.search(r"4 *(\w+ )*bytes", text) and re.search("value *of", text): return True
    if any(int(n) > 512 for n in re.findall(r"\d+", text) if len(n) > 2): return True
    for low, high in re.findall(r"([0-9A-Fa-f_ ]+)\bto\b([0-9A-Fa-f_ ]+)", text):
        try: low, high = (int(re.sub(r"[ _]", "", n) or "0", 16) for n in (low, high))
        except ValueError: continue
        if high - low > 1 << 20: return True
    return False


def refused(answer):
    """Whether the port stopped at a limit."""
    return '["limit"]' in json.dumps(answer)
