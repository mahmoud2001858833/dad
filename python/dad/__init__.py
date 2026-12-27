"""الجسر بين بايثون وضاد. ملف واحد يعمل في الجهتين:

- ``استورد بايثون`` في برنامج ضاد يشغّل بايثون، وفيها هذا الملف ينفذ ما تطلبه ضاد.
- ``import dad`` في برنامج بايثون يشغّل ضاد، ثم ``dad.import_module("حساب.dad")``.

لا يحتاج إلا المكتبة القياسية، ويعمل من بايثون 3.8 فما بعد. شرح الرسائل في
docs/DECISIONS/0020-python.md، والطرف الآخر في crates/dad_std/src/python.rs.
"""

import array
import codecs
import importlib
import io
import math
import operator
import os
import sys
import threading
import traceback
import weakref
from struct import Struct

__all__ = ["import_module", "eval", "run", "Error", "Stop", "Function", "Object"]

_U32 = Struct("<I")
_U64 = Struct("<Q")
_I64 = Struct("<q")
_F64 = Struct("<d")
_REF = Struct("<QQBI")
_PAIR = Struct("<QQ")
_MIN, _MAX = -(1 << 63), (1 << 63) - 1
_DEEPEST = 200
_HERE = __file__ if "__file__" in globals() else "<dad>"

# كيف تعبر قوائم بايثون وقواميسها إلى ضاد.
_LIVE, _COPY, _DEEP = 0, 1, 2


class Error(Exception):
    """خطأ رفعته ضاد. ``kind`` اسم صنفه، و``value`` كائنه، و``file`` و``line`` مكانه في برنامج ضاد."""

    kind = "خطأ"
    message = ""
    file = None
    line = None
    value = None

    def __str__(self):
        return self.message


class Stop(BaseException):
    """ضاد تطلب التوقف: اخرج() أو Ctrl+C. ليس خطأ، فلا يلتقطه ``except Exception``."""

    kind = "خروج_النظام"
    message = ""
    value = None

    def __str__(self):
        return self.message


# ليعمل except KeyError وhasattr وغيرهما مع أخطاء ضاد المقابلة.
_ERRORS = {
    name: type(base.__name__, (Error, base), {"__module__": __name__, "__str__": Error.__str__})
    for name, base in {
        "خطأ_خاصية": AttributeError,
        "خطأ_مفتاح": KeyError,
        "خطأ_فهرس": IndexError,
        "خطأ_قيمة": ValueError,
        "خطأ_نوع": TypeError,
        "خطأ_اسم": NameError,
        "خطأ_قسمة_على_صفر": ZeroDivisionError,
    }.items()
}


class _Proxy:
    """قيمة في ضاد، وهنا رقمها. تبقى حية هناك حتى تُحذف من هنا."""

    __slots__ = ("_dad_link", "_dad_id", "_dad_count", "__name__", "__weakref__")

    def __init__(self, link, id, name):
        put = object.__setattr__
        put(self, "_dad_link", link)
        put(self, "_dad_id", id)
        put(self, "_dad_count", 0)
        put(self, "__name__", name)

    def __del__(self):
        # قد يعمل في أي وقت وأي خيط، فلا نكتب في الأنبوب من هنا.
        self._dad_link.dropped.append((self._dad_id, self._dad_count))

    def _dad_ask(self, what, *values):
        return self._dad_link.request(what, (self,) + values)

    def __getattr__(self, name):
        if name.startswith("__") and name.endswith("__") or name.startswith("_dad_"):
            raise AttributeError(name)
        return self._dad_ask("attr", name)

    def __setattr__(self, name, value):
        if name in _Proxy.__slots__:
            object.__setattr__(self, name, value)
        else:
            self._dad_ask("setattr", name, value)

    def __call__(self, *args, **kwargs):
        named = tuple(x for pair in kwargs.items() for x in pair)
        return self._dad_ask("call", args, named)

    def __str__(self):
        return self._dad_ask("str")

    def __repr__(self):
        return self._dad_ask("repr")


class Function(_Proxy):
    """دالة من ضاد، تُستدعى كأي دالة."""

    __slots__ = ()


class Object(_Proxy):
    """كائن أو قائمة أو قاموس من ضاد. ما يتغير هنا يتغير هناك."""

    __slots__ = ()

    def __getitem__(self, key):
        if isinstance(key, slice):
            return self._dad_ask("slice", key.start, key.stop, key.step)
        return self._dad_ask("index", key)

    def __setitem__(self, key, value):
        self._dad_ask("setindex", key, value)

    def __delitem__(self, key):
        self._dad_ask("delindex", key)

    def __len__(self):
        return self._dad_ask("len")

    def __bool__(self):
        return self._dad_ask("bool")

    def __iter__(self):
        return self._dad_ask("iter")

    def __contains__(self, item):
        return self._dad_ask("contains", item)

    def __hash__(self):
        return self._dad_ask("hash")


class Iterator(_Proxy):
    __slots__ = ()

    def __iter__(self):
        return self

    def __next__(self):
        found = self._dad_ask("next")
        if found is None:
            raise StopIteration
        return found[0]


_KINDS = (Function, Object, Iterator)
_BINARY = {
    "+": operator.add,
    "-": operator.sub,
    "*": operator.mul,
    "/": operator.truediv,
    "//": operator.floordiv,
    "%": operator.mod,
    "**": operator.pow,
    "|": operator.or_,
    "&": operator.and_,
    "==": operator.eq,
    "!=": operator.ne,
    "<": operator.lt,
    ">": operator.gt,
    "<=": operator.le,
    ">=": operator.ge,
}


def _operators():
    def forward(op):
        return lambda self, other: self._dad_link.request("binary", (op, self, other))

    def backward(op):
        return lambda self, other: self._dad_link.request("binary", (op, other, self))

    for op, f in _BINARY.items():
        name = f.__name__.strip("_")
        setattr(Object, "__%s__" % name, forward(op))
        if op not in ("==", "!=", "<", ">", "<=", ">="):
            setattr(Object, "__r%s__" % name, backward(op))


_operators()


class _Ref:
    """يعبر كما هو كائناً من بايثون، ولو كان له مقابل في ضاد."""

    def __init__(self, value):
        self.value = value


class _Copied:
    def __init__(self, value, how):
        self.value, self.how = value, how


def _weight(v):
    """حجمه التقريبي، ليعرف جامع ضاد متى يستحق أن يعمل."""
    try:
        t = type(v)
        if t in (list, dict, set, bytes, bytearray, str, tuple, int):
            return sys.getsizeof(v)
        if getattr(t, "nbytes", None) is not None and getattr(v, "base", None) is None:
            return int(v.nbytes)
    except Exception:
        pass
    return 64


class _Link:
    def __init__(self, reader, writer):
        self.reader, self.writer = reader, writer
        self.lock = threading.RLock()
        self.owner = threading.get_ident()
        self.dropped = []
        self.proxies = weakref.WeakValueDictionary()
        # الرقم ← [الكائن، كم مرة أُرسل]، ومن عنوانه إلى رقمه.
        self.lent = {}
        self.known = {}
        self.trail = []
        self.last = 0
        self.closed = False
        # هل تعمل الآن شيفرة المستخدم؟ Ctrl+C يوقفها وحدها.
        self.running = False

    # ───── الأنبوب ─────

    def send(self, kind, body=b""):
        mine = threading.get_ident() == self.owner
        was = self.running
        if mine:
            # Ctrl+C في وسط رسالة يقطعها، فينتظر نهايتها.
            self.running = False
        try:
            self.write(kind, body)
        finally:
            if mine:
                self.running = was

    def write(self, kind, body):
        with self.lock:
            self.writer.write(_U32.pack(1 + len(body)) + kind)
            self.writer.write(body)
            # بعد الرسالة لا قبلها: قد يكون فيها رقم ما حُذف للتو.
            if self.dropped:
                gone, self.dropped = self.dropped, []
                told = b"".join(_PAIR.pack(*g) for g in gone)
                self.writer.write(_U32.pack(1 + len(told)) + b"X" + told)
            self.writer.flush()

    def receive(self):
        """الرسالة التالية، أو None عند إغلاق الطرف الآخر."""
        was, self.running = self.running, False
        try:
            head = self.reader.read(4)
            if len(head) < 4:
                self.closed = True
                return None
            body = self.reader.read(_U32.unpack(head)[0])
            return body[:1], body
        finally:
            self.running = was

    def forget(self, id, count):
        entry = self.lent.get(id)
        if entry is not None:
            entry[1] -= count
            if entry[1] <= 0:
                del self.known[_address(entry[0])]
                del self.lent[id]

    def packed(self, write):
        """يبني رسالة. إن فشل بناؤها فما أُعير فيها لم يصل، فنستعيده."""
        out, self.trail = bytearray(), []
        try:
            write(out)
        except BaseException:
            for id in self.trail:
                self.forget(id, 1)
            raise
        return out

    def request(self, what, values):
        """يطلب من ضاد، وينفذ ما تطلبه هي قبل أن تجيب."""
        if threading.get_ident() != self.owner:
            raise RuntimeError("قيم ضاد تُستعمل من خيط واحد: الذي بدأ الجسر")
        if self.closed:
            raise RuntimeError("انتهى عمل ضاد، فلا يمكن استعمال قيمها")

        def write(out):
            self.put(out, what, _LIVE)
            self.items(out, b"t", values, _COPY)

        self.send(b"Q", self.packed(write))
        while True:
            got = self.receive()
            if got is None:
                raise RuntimeError("انتهى عمل ضاد قبل أن تجيب")
            kind, body = got
            if kind == b"V":
                return self.get(body, 1)[0]
            if kind == b"E":
                raise self.failure(self.get(body, 1)[0])
            self.other(kind, body)

    def other(self, kind, body):
        if kind == b"Q":
            self.answer(body)
        elif kind == b"X":
            for id, count in _PAIR.iter_unpack(body[1:]):
                self.forget(id, count)
        elif kind == b"O":
            sys.stdout.write(body[1:].decode("utf-8"))

    def answer(self, body):
        was = self.running
        try:
            what, at = self.get(body, 1)
            values, _ = self.get(body, at)
            self.running = True
            try:
                made = _OPS[what](self, *values)
            finally:
                self.running = was
            _flush()
            kind, out = b"V", self.packed(lambda out: self.put(out, made, _LIVE))
        except BaseException as e:
            _flush()
            told = _explain(e)
            kind, out = b"E", self.packed(lambda out: self.items(out, b"t", told, _LIVE))
            # الأثر يحمل متغيرات كل دالة مر بها الخطأ، ولا نحتاجه بعد الآن.
            e.__traceback__ = None
        # ما بقي في هذه المتغيرات يعيش حتى الطلب التالي.
        values = made = told = None
        self.send(kind, out)

    def serve(self):
        while True:
            got = self.receive()
            if got is None:
                return
            self.other(*got)

    def failure(self, told):
        kind, message, file, line, is_error, value = told
        if isinstance(value, BaseException):
            # خطأ بايثون مر من دالة في ضاد، ويعود كما كان.
            return value
        made = _ERRORS.get(kind, Error) if is_error else Stop
        e = made(message)
        e.kind, e.message, e.value = kind, message, value
        if is_error:
            e.file, e.line = file, line
        return e

    # ───── القيم ─────

    def put(self, out, v, how, depth=0):
        t = type(v)
        if v is None:
            out += b"N"
        elif t is bool:
            out += b"T" if v else b"F"
        elif t is int:
            if _MIN <= v <= _MAX:
                out += b"i"
                out += _I64.pack(v)
            else:
                raw = v.to_bytes(v.bit_length() // 8 + 1, "little", signed=True)
                out += b"b" + _U32.pack(len(raw)) + raw
        elif t is float and math.isfinite(v):
            out += b"f"
            out += _F64.pack(v)
        elif t is str:
            try:
                raw = v.encode("utf-8")
            except UnicodeEncodeError:
                return self.reference(out, v)
            out += b"s"
            out += _U32.pack(len(raw))
            out += raw
        elif isinstance(v, _Proxy) and v._dad_link is self:
            out += b"B" + _U64.pack(v._dad_id)
        elif t is tuple:
            self.items(out, b"t", v, how, depth)
        elif t is _Ref:
            self.reference(out, v.value)
        elif t is _Copied:
            self.put(out, v.value, v.how, depth)
        elif how and t is list:
            self.sequence(out, v, how, depth)
        elif how and t is dict:
            self.pairs(out, v, how, depth)
        elif how and t is set:
            self.items(out, b"S", v, how, depth)
        elif how == _DEEP and t in (bytes, bytearray):
            out += b"y" + _U32.pack(len(v)) + v
        elif how == _DEEP and self.deeper(out, v, depth):
            pass
        elif how == _DEEP and depth == 0:
            raise TypeError("لا مقابل في ضاد لكائن من النوع «%s»" % t.__name__)
        else:
            numpy = sys.modules.get("numpy")
            if numpy is not None and isinstance(v, numpy.generic):
                # عدد واحد من مصفوفة: عدد عادي، لا كائن.
                plain = v.item()
                if type(plain) in (bool, int, float, str):
                    return self.put(out, plain, how, depth)
            self.reference(out, v)

    def nested(self, depth):
        if depth >= _DEEPEST:
            raise ValueError("القيمة متداخلة أعمق من أن تُنسخ، أو تحتوي نفسها")
        return depth + 1

    def items(self, out, tag, values, how, depth=0):
        depth = self.nested(depth)
        out += tag + _U32.pack(len(values))
        for v in values:
            self.put(out, v, how, depth)

    def sequence(self, out, v, how, depth):
        # قائمة أعداد من نوع واحد، كقائمة طويلة لمصفوفة، تعبر كتلة واحدة.
        kinds = set(map(type, v)) if len(v) > 16 else ()
        try:
            if kinds == {int}:
                raw = array.array("q", v).tobytes()
                out += b"I" + _U32.pack(len(v)) + raw
                return
            if kinds == {float} and all(map(math.isfinite, v)):
                raw = array.array("d", v).tobytes()
                out += b"G" + _U32.pack(len(v)) + raw
                return
        except OverflowError:
            pass
        self.items(out, b"l", v, how, depth)

    def pairs(self, out, v, how, depth):
        depth = self.nested(depth)
        out += b"d" + _U32.pack(len(v))
        for k, x in v.items():
            self.put(out, k, how, depth)
            self.put(out, x, how, depth)

    def deeper(self, out, v, depth):
        """ما له معنى في ضاد وإن لم يكن من نوع أساسي. يرجع: هل كُتب؟"""
        from collections import abc

        for base in (bool, int, float, str):
            if isinstance(v, base):
                plain = base.__str__(v) if base is str else base(v)
                if base is float and not math.isfinite(plain):
                    return False
                self.put(out, plain, _DEEP, depth)
                return True
        if isinstance(v, abc.Mapping):
            self.pairs(out, v, _DEEP, depth)
        elif isinstance(v, (abc.Set, frozenset)) and not isinstance(v, abc.MappingView):
            self.items(out, b"S", v, _DEEP, depth)
        elif isinstance(v, tuple):
            self.items(out, b"t", v, _DEEP, depth)
        elif hasattr(v, "tolist") and not isinstance(v, type):
            self.put(out, v.tolist(), _DEEP, self.nested(depth))
        elif type(v).__name__ == "DataFrame" and hasattr(v, "to_dict"):
            self.put(out, v.to_dict("list"), _DEEP, self.nested(depth))
        elif isinstance(v, (abc.Sequence, abc.MappingView, abc.Iterator, array.array)):
            self.sequence(out, list(v), _DEEP, depth)
        else:
            return False
        return True

    def reference(self, out, v):
        address = _address(v)
        id = self.known.get(address)
        if id is None:
            self.last += 1
            id = self.known[address] = self.last
            self.lent[id] = [v, 0]
        self.lent[id][1] += 1
        self.trail.append(id)
        out += b"R" + _REF.pack(id, _weight(v), 0, 0)

    def get(self, b, at):
        """القيمة التي تبدأ عند at، ومكان ما بعدها."""
        tag = b[at : at + 1]
        at += 1
        if tag == b"N":
            return None, at
        if tag == b"T":
            return True, at
        if tag == b"F":
            return False, at
        if tag == b"i":
            return _I64.unpack_from(b, at)[0], at + 8
        if tag == b"f":
            return _F64.unpack_from(b, at)[0], at + 8
        if tag == b"B":
            return self.lent[_U64.unpack_from(b, at)[0]][0], at + 8
        if tag == b"r":
            start, stop, step = Struct("<qqq").unpack_from(b, at)
            return range(start, stop, step), at + 24
        if tag == b"R":
            id, _, kind, n = _REF.unpack_from(b, at)
            at += _REF.size
            proxy = self.proxies.get(id)
            if proxy is None:
                name = b[at : at + n].decode("utf-8")
                proxy = self.proxies[id] = _KINDS[kind](self, id, name)
            object.__setattr__(proxy, "_dad_count", proxy._dad_count + 1)
            return proxy, at + n
        n = _U32.unpack_from(b, at)[0]
        at += 4
        if tag == b"s":
            return b[at : at + n].decode("utf-8"), at + n
        if tag == b"y":
            return bytes(b[at : at + n]), at + n
        if tag == b"b":
            return int.from_bytes(b[at : at + n], "little", signed=True), at + n
        if tag in (b"I", b"G"):
            out = array.array("q" if tag == b"I" else "d")
            out.frombytes(b[at : at + 8 * n])
            return out.tolist(), at + 8 * n
        if tag == b"d":
            made = {}
            for _ in range(n):
                k, at = self.get(b, at)
                made[k], at = self.get(b, at)
            return made, at
        items = []
        for _ in range(n):
            v, at = self.get(b, at)
            items.append(v)
        if tag == b"t":
            return tuple(items), at
        return (set(items) if tag == b"S" else items), at


_address = id


# ───── ما تطلبه ضاد من بايثون ─────


def _explain(e):
    """النوع، والرسالة، والأثر، ومكانه في شيفرة المستخدم، وكائن الخطأ."""
    if isinstance(e, (Error, Stop)) and e.value is not None:
        return (e.kind, e.message, "", None, None, e.value)
    kind = type(e).__name__
    try:
        message = str(e.args[0]) if isinstance(e, KeyError) and len(e.args) == 1 else str(e)
    except Exception:
        message = ""
    file = line = None
    trace = ""
    try:
        told = traceback.TracebackException(type(e), e, e.__traceback__)
        kept = [f for f in told.stack if f.filename not in (_HERE, "<dad>")]
        told.stack = traceback.StackSummary.from_list(kept)
        if kept:
            trace = "".join(told.format())
        libraries = tuple(
            os.path.join(p, "") for p in {sys.prefix, sys.base_prefix, os.path.dirname(os.__file__)}
        )
        # أقرب سطر إلى الخطأ من شيفرة المستخدم، لا من داخل مكتبة.
        mine = [f for f in kept if not f.filename.startswith(libraries + ("<frozen",))]
        if mine:
            file, line = mine[-1].filename, mine[-1].lineno
        if isinstance(e, SyntaxError) and e.lineno:
            file, line, message = e.filename, e.lineno, e.msg
    except Exception:
        pass
    return (kind, message, trace, file, line, _Ref(e))


def _attr(link, o, name):
    try:
        return (getattr(o, name),)
    except AttributeError:
        if name in dir(type(o)):
            # الخاصية موجودة، والخطأ من داخلها.
            raise
    if isinstance(o, type(sys)) and hasattr(o, "__path__"):
        full = o.__name__ + "." + name
        try:
            return (importlib.import_module(full),)
        except ModuleNotFoundError as e:
            if e.name != full:
                raise
    return None


def _next(link, it):
    try:
        return (next(it),)
    except StopIteration:
        return None


def _managed(link, o):
    enter, leave = getattr(type(o), "__enter__", None), getattr(type(o), "__exit__", None)
    if enter is None or leave is None:
        return None

    def exit(kind, error, trace):
        if error is None:
            leave(o, None, None, None)
            return None
        e = error
        if not isinstance(e, BaseException):
            try:
                e = error.الاستثناء
            except AttributeError:
                kind = error.النوع
                is_error = kind not in ("خروج_النظام", "مقاطعة_المستخدم", "إغلاق_المولد")
                e = link.failure((kind, str(error), None, None, is_error, error))
        return True if leave(o, type(e), e, None) else None

    return (_Ref(lambda: enter(o)), _Ref(exit))


def _main():
    return sys.modules["__main__"].__dict__


def _eval(link, code):
    import builtins

    return builtins.eval(compile(code.strip(), "<بايثون>", "eval"), _main())


def _exec(link, code):
    exec(compile(code, "<بايثون>", "exec"), _main())


def _to_dad(link, v):
    from collections import abc

    # قد لا ينتهي المكرر، فنجمعه هنا حيث يوقفه Ctrl+C.
    return _Copied(list(v) if isinstance(v, abc.Iterator) else v, _DEEP)


def _set(o, k, v):
    o[k] = v


def _delete(o, k):
    del o[k]


_OPS = {
    "import": lambda link, name: importlib.import_module(name),
    "eval": _eval,
    "exec": _exec,
    "call": lambda link, f, args, named: f(*args, **dict(zip(named[::2], named[1::2]))),
    "attr": _attr,
    "setattr": lambda link, o, name, v: setattr(o, name, v),
    "delattr": lambda link, o, name: delattr(o, name),
    "index": lambda link, o, k: o[k],
    "setindex": lambda link, o, k, v: _set(o, k, v),
    "delindex": lambda link, o, k: _delete(o, k),
    "slice": lambda link, o, a, b, c: o[a:b:c],
    "setslice": lambda link, o, a, b, c, v: _set(o, slice(a, b, c), v),
    "delslice": lambda link, o, a, b, c: _delete(o, slice(a, b, c)),
    "binary": lambda link, op, a, b: _BINARY[op](a, b),
    "neg": lambda link, o: -o,
    "pos": lambda link, o: +o,
    "contains": lambda link, o, x: bool(x in o),
    "iter": lambda link, o: _Ref(iter(o)),
    "next": _next,
    "list": lambda link, o: _Items(o),
    "len": lambda link, o: len(o),
    "str": lambda link, o: _shown(str(o)),
    "repr": lambda link, o: _shown(repr(o)),
    "bool": lambda link, o: bool(o),
    "int": lambda link, o: int(o),
    "float": lambda link, o: float(o),
    "hash": lambda link, o: hash(o),
    "dir": lambda link, o: tuple(n for n in dir(o) if not n.startswith("_")),
    "managed": _managed,
    "keep": lambda link, v: _Ref(v),
    "to_dad": _to_dad,
    "count": lambda link: len(link.lent),
    "info": lambda link: (sys.executable or "", ".".join(map(str, sys.version_info[:3]))),
}


def _shown(text):
    return text.encode("utf-8", "replace").decode("utf-8")


def _flush():
    try:
        sys.stdout.flush()
    except Exception:
        pass


class _Out(io.RawIOBase):
    """sys.stdout في بايثون: يصل إلى ضاد، فتطبعه في مكانه بين ما تطبعه هي."""

    def __init__(self, link):
        self.link = link
        self.decode = codecs.getincrementaldecoder("utf-8")("replace").decode

    def writable(self):
        return True

    def write(self, data):
        data = bytes(data)
        text = self.decode(data)
        if text:
            self.link.send(b"O", text.encode("utf-8"))
        return len(data)


class _Items:
    """عناصر الكائن في قائمة ضاد، وكل عنصر كما هو."""

    def __init__(self, o):
        self.items = list(o)


def _put_items(put):
    def wrapped(self, out, v, how, depth=0):
        if type(v) is _Items:
            return self.items(out, b"l", v.items, _LIVE, depth)
        return put(self, out, v, how, depth)

    return wrapped


_Link.put = _put_items(_Link.put)


def _child():
    """نحن العملية التي شغّلتها ضاد: الأنبوبان على 0 و1."""
    global _link
    reader, writer = os.dup(0), os.dup(1)
    if os.name == "nt":
        import msvcrt

        for fd in (reader, writer):
            msvcrt.setmode(fd, os.O_BINARY)
    nothing = os.open(os.devnull, os.O_RDONLY)
    os.dup2(nothing, 0)
    os.close(nothing)
    # مكتبة بلغة C تكتب على 1 مباشرة، فلا تختلط كتابتها برسائلنا.
    os.dup2(2, 1)
    _link = _Link(os.fdopen(reader, "rb"), os.fdopen(writer, "wb"))
    raw = io.BufferedWriter(_Out(_link))
    # newline: بدونه يكتب بايثون \r\n على ويندوز، وضاد تكتب \n في كل مكان.
    sys.stdout = io.TextIOWrapper(
        raw, encoding="utf-8", errors="replace", newline="\n", line_buffering=True
    )
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(newline="\n")
    sys.path[0] = _folder
    sys.argv = [""]
    try:
        import signal

        def interrupted(number, frame):
            if _link.running:
                raise KeyboardInterrupt

        signal.signal(signal.SIGINT, interrupted)
    except (ImportError, ValueError):
        pass
    out = bytearray()
    _link.put(out, ".".join(map(str, sys.version_info[:3])), _LIVE)
    _link.send(b"V", out)
    _link.serve()


# ───── ما تطلبه بايثون من ضاد ─────

_link = None


def _dad():
    global _link
    if _link is None or _link.closed:
        import shutil
        import subprocess

        program = os.environ.get("DAD_EXE") or shutil.which("dad")
        if not program:
            raise RuntimeError("لم أجد البرنامج dad. ثبّته، أو ضع مساره في متغير البيئة DAD_EXE")
        process = subprocess.Popen(
            [program, "python-bridge"], stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )
        _link = _Link(process.stdout, process.stdin)
        _link.process = process

        def close(link=_link):
            link.closed = True
            try:
                link.writer.close()
            except OSError:
                pass
            process.wait()
            link.reader.close()

        import atexit

        atexit.register(close)
    return _link


def import_module(path):
    """وحدة من ملف ضاد. دوالها وأصنافها أسماء بعد النقطة: ``حساب.جمع(1, 2)``."""
    return _dad().request("module", (os.path.abspath(os.fspath(path)),))


def eval(code):
    """قيمة تعبير بلغة ضاد: ``dad.eval("١ + ٢")``."""
    return _dad().request("eval", (code,))


def run(code):
    """ينفذ جملاً بلغة ضاد. ما تعرّفه يبقى لما بعدها، ولـ ``dad.eval``."""
    _dad().request("exec", (code,))
