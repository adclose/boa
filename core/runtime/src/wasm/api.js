// The `WebAssembly` namespace, on top of the functions in `native`. These identify modules,
// memories, tables and globals by numbers.
//
// See https://webassembly.github.io/spec/js-api/
(function (native) {
    "use strict";
    const secret = {};
    const idOf = new WeakMap();
    const objects = { memory: new Map(), table: new Map(), global: new Map() };

    const defineError = (name) => {
        const constructor = class extends Error {
            constructor(message, options) {
                super(message, options);
            }
        };
        Object.defineProperty(constructor, "name", { value: name, configurable: true });
        Object.defineProperty(constructor.prototype, "name", {
            value: name, writable: true, configurable: true,
        });
        return constructor;
    };
    const CompileError = defineError("CompileError");
    const LinkError = defineError("LinkError");
    const RuntimeError = defineError("RuntimeError");
    native.setErrors(CompileError, LinkError, RuntimeError);

    const get = (object, kind) => {
        const entry = typeof object === "object" && object !== null && idOf.get(object);
        if (!entry || (kind && entry.kind !== kind)) {
            throw new TypeError(`The object is not a WebAssembly ${kind}`);
        }
        return entry.id;
    };
    const isA = (object, kind) =>
        typeof object === "object" && object !== null && idOf.get(object)?.kind === kind;

    // The object for a memory, table or global that native code refers to
    const wrap = (kind, id) => {
        let object = objects[kind].get(id);
        if (!object) {
            object = Object.create({ memory: Memory, table: Table, global: Global }[kind].prototype);
            register(object, kind, id);
        }
        return object;
    };
    const register = (object, kind, id) => {
        idOf.set(object, { kind, id });
        objects[kind]?.set(id, object);
    };

    const bytesOf = (source) => {
        if (ArrayBuffer.isView(source)) {
            return source.buffer.slice(source.byteOffset, source.byteOffset + source.byteLength);
        }
        if (Object.prototype.toString.call(source) === "[object ArrayBuffer]") return source;
        if (Object.prototype.toString.call(source) === "[object SharedArrayBuffer]") {
            return new Uint8Array(source).slice().buffer;
        }
        throw new TypeError("The first argument must be an ArrayBuffer or a view of one");
    };

    const limit = (value, name, max = 0xffffffff) => {
        const number = Number(value);
        if (!Number.isFinite(number) || Math.trunc(number) < 0 || Math.trunc(number) > max) {
            throw new TypeError(`'${name}' is out of range`);
        }
        return Math.trunc(number);
    };
    const limits = (descriptor, max) => {
        if (typeof descriptor !== "object" || descriptor === null) {
            throw new TypeError("The descriptor must be an object");
        }
        const read = (name) => {
            const value = descriptor[name];
            return value === undefined ? undefined : limit(value, name, max);
        };
        const initial = read("initial");
        const maximum = read("maximum");
        const minimum = initial ?? read("minimum");
        if (minimum === undefined) throw new TypeError("'initial' is required");
        if (initial !== undefined && descriptor.minimum !== undefined) {
            throw new TypeError("'initial' and 'minimum' can't be used together");
        }
        if (maximum !== undefined && maximum < minimum) {
            throw new RangeError("'maximum' is less than 'initial'");
        }
        return [minimum, maximum];
    };

    class Module {
        constructor(bytes) {
            register(this, "module", native.compile(bytesOf(bytes)));
        }
        static exports(module) {
            return native.exports(get(module, "module")).map(([name, kind]) => ({ name, kind }));
        }
        static imports(module) {
            return native.imports(get(module, "module"))
                .map(([module, name, kind]) => ({ module, name, kind }));
        }
        static customSections(module, name) {
            if (name === undefined) throw new TypeError("The name is required");
            return native.customSections(get(module, "module"), String(name));
        }
    }

    const instantiateModule = (instance, module, importObject) => {
        const id = get(module, "module");
        const imports = native.imports(id);
        if (importObject !== undefined &&
            (typeof importObject !== "object" || importObject === null) &&
            typeof importObject !== "function") {
            throw new TypeError("The imports must be an object");
        }
        if (importObject === undefined && imports.length > 0) {
            throw new TypeError("This module needs an object with its imports");
        }
        const values = imports.map(([moduleName, name, kind]) => {
            const from = importObject[moduleName];
            const where = `Import "${moduleName}" "${name}"`;
            if ((typeof from !== "object" || from === null) && typeof from !== "function") {
                throw new TypeError(`${where}: the module is not an object`);
            }
            const value = from[name];
            if (kind === "function") {
                if (typeof value !== "function") {
                    throw new LinkError(`${where}: a function is required`);
                }
                return value;
            }
            if (isA(value, kind)) return [get(value, kind)];
            if (kind === "global" && value !== undefined && !isA(value)) return value;
            throw new LinkError(`${where}: a WebAssembly ${kind} is required`);
        });
        const exports = Object.create(null);
        for (const [name, kind, value] of native.instantiate(id, values)) {
            exports[name] = kind === "function" ? value : wrap(kind, value);
        }
        idOf.set(instance, { kind: "instance", id: Object.freeze(exports) });
        native.start();
    };

    class Instance {
        constructor(module, importObject = undefined) {
            instantiateModule(this, module, importObject);
        }
        get exports() {
            return get(this, "instance");
        }
    }

    class Memory {
        constructor(descriptor) {
            const [minimum, maximum] = limits(descriptor, 65536);
            if (descriptor.shared) throw new TypeError("Shared memories aren't supported");
            register(this, "memory", native.memoryNew(minimum, maximum));
        }
        grow(delta) {
            const id = get(this, "memory");
            return native.memoryGrow(id, limit(delta, "delta"));
        }
        get buffer() {
            return native.memoryBuffer(get(this, "memory"));
        }
    }

    class Table {
        constructor(descriptor, value = undefined) {
            const element = String(Object(descriptor).element);
            if (!["anyfunc", "funcref", "externref"].includes(element)) {
                throw new TypeError("'element' must be 'anyfunc' or 'externref'");
            }
            const [minimum, maximum] = limits(descriptor);
            const isExtern = element === "externref";
            const initial = arguments.length < 2 && !isExtern ? null : value;
            register(this, "table", native.tableNew(isExtern, minimum, maximum, initial));
        }
        get length() {
            return native.tableLength(get(this, "table"));
        }
        get(index) {
            return native.tableGet(get(this, "table"), limit(index, "index"));
        }
        set(index, value = undefined) {
            const id = get(this, "table");
            const isMissing = arguments.length < 2;
            native.tableSet(id, limit(index, "index"), value, isMissing);
        }
        grow(delta, value = undefined) {
            const id = get(this, "table");
            return native.tableGrow(id, limit(delta, "delta"), value, arguments.length < 2);
        }
    }

    class Global {
        constructor(descriptor, value = undefined) {
            if (typeof descriptor !== "object" || descriptor === null) {
                throw new TypeError("The descriptor must be an object");
            }
            const isMutable = Boolean(descriptor.mutable);
            const type = String(descriptor.value);
            const isMissing = value === undefined;
            register(this, "global", native.globalNew(type, isMutable, value, isMissing));
        }
        get value() {
            return native.globalGet(get(this, "global"));
        }
        set value(value) {
            native.globalSet(get(this, "global"), value);
        }
        valueOf() {
            return native.globalGet(get(this, "global"));
        }
    }

    const compile = async (bytes) => new Module(bytes);
    const instantiate = async (source, importObject) => {
        if (isA(source, "module")) return new Instance(source, importObject);
        const module = await compile(source);
        return { module, instance: new Instance(module, importObject) };
    };
    const bytesOfResponse = async (source) => {
        const response = await source;
        if (typeof response?.arrayBuffer !== "function") {
            throw new TypeError("The first argument must be a Response");
        }
        if (response.ok === false) throw new TypeError("The response has an error status");
        return response.arrayBuffer();
    };

    const WebAssembly = {};
    Object.defineProperty(WebAssembly, Symbol.toStringTag, {
        value: "WebAssembly", configurable: true,
    });
    const define = (name, value, enumerable) => Object.defineProperty(WebAssembly, name, {
        value, enumerable, writable: true, configurable: true,
    });
    const classes = { Module, Instance, Memory, Table, Global };
    for (const [name, constructor] of Object.entries(classes)) {
        Object.defineProperty(constructor.prototype, Symbol.toStringTag, {
            value: `WebAssembly.${name}`, configurable: true,
        });
        // Like the members of other interfaces
        for (const owner of [constructor, constructor.prototype]) {
            for (const key of Object.getOwnPropertyNames(owner)) {
                const property = Object.getOwnPropertyDescriptor(owner, key);
                if (["constructor", "prototype", "name", "length"].includes(key) &&
                    !property.get) continue;
                Object.defineProperty(owner, key, { ...property, enumerable: true });
            }
        }
        define(name, constructor, false);
    }
    for (const error of [CompileError, LinkError, RuntimeError]) define(error.name, error, false);
    const functions = {
        validate(bytes) {
            return native.validate(bytesOf(bytes));
        },
        compile(bytes) {
            return compile(bytes);
        },
        instantiate(bytes, importObject = undefined) {
            return instantiate(bytes, importObject);
        },
        async compileStreaming(source) {
            return new Module(await bytesOfResponse(source));
        },
        async instantiateStreaming(source, importObject = undefined) {
            return instantiate(await bytesOfResponse(source), importObject);
        },
    };
    for (const [name, value] of Object.entries(functions)) define(name, value, true);
    return WebAssembly;
})
