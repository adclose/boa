//! The [`WebAssembly`][spec] namespace, which runs modules with the interpreter [`wasmi`].
//!
//! The classes are written in JavaScript, in `api.js`. They are created once a script uses
//! `WebAssembly`, so that other scripts don't pay for them.
//!
//! [spec]: https://webassembly.github.io/spec/js-api/

mod binary;
#[cfg(test)]
mod tests;

use boa_engine::bigint::JsBigInt;
use boa_engine::object::builtins::{JsArray, JsArrayBuffer};
use boa_engine::object::{FunctionObjectBuilder, JsObject};
use boa_engine::property::PropertyDescriptor;
use boa_engine::{
    Context, Finalize, JsArgs, JsError, JsNativeError, JsResult, JsString, JsValue, NativeFunction,
    Source, Trace, js_string,
};
use boa_gc::{Gc, GcRefCell};
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;
use wasmi::{
    AsContext, Config, Engine, Extern, ExternRef, ExternType, Func, FuncType, Global, Instance,
    Memory, MemoryType, Module, Mutability, Nullable, Ref, RefType, ResumableCall, Store, Table,
    TableType, Val, ValType,
};

/// Raised by an imported function, to pause until JavaScript has been called
#[derive(Debug, Clone)]
struct HostCall {
    /// The index in [`State::values`] of what to call
    callee: usize,
    args: Vec<Val>,
}

impl std::fmt::Display for HostCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a call of a JavaScript function")
    }
}

impl std::error::Error for HostCall {}
impl wasmi::errors::HostError for HostCall {}

/// What the modules of a realm share
///
/// JavaScript values that `WebAssembly` refers to are only known by their index to the store, so
/// that the garbage collector can see all of them here.
#[derive(Trace, Finalize)]
struct State {
    #[unsafe_ignore_trace]
    store: Rc<RefCell<Store<()>>>,
    #[unsafe_ignore_trace]
    modules: RefCell<Vec<CompiledModule>>,
    /// The memories, tables and globals that scripts know, by their number
    #[unsafe_ignore_trace]
    externs: RefCell<Vec<Extern>>,
    /// The numbers of [`Self::externs`] and the indices in [`Self::functions`], by identity
    #[unsafe_ignore_trace]
    known: RefCell<HashMap<String, usize>>,
    /// The function objects for functions of modules
    functions: GcRefCell<Vec<JsObject>>,
    /// Which functions these are
    funcs: GcRefCell<HashMap<JsObject, FuncHandle>>,
    /// Imported functions, and values that were passed as an `externref`
    values: GcRefCell<Vec<JsValue>>,
    /// The references to values that were passed as an `externref`, so that passing one again
    /// doesn't need another one
    references: GcRefCell<HashMap<JsValue, ReferenceHandle>>,
    /// The buffers of memories which scripts asked for
    buffers: GcRefCell<Vec<BufferEntry>>,
    /// `CompileError`, `LinkError` and `RuntimeError`
    errors: GcRefCell<Vec<JsObject>>,
    /// The start function of the instance that is being created
    #[unsafe_ignore_trace]
    pending_start: RefCell<Option<Func>>,
}

#[derive(Clone)]
struct CompiledModule {
    module: Module,
    /// The positions of its imports in `module.imports()`, in the order of the module, which
    /// `wasmi` doesn't keep
    imports: Rc<[usize]>,
    /// In the order of the module as well, with the index of each item
    exports: Rc<[(String, u32, ExternType)]>,
}

#[derive(Trace, Finalize)]
struct FuncHandle(#[unsafe_ignore_trace] Func);

#[derive(Trace, Finalize)]
struct ReferenceHandle(#[unsafe_ignore_trace] ExternRef);

#[derive(Trace, Finalize)]
struct BufferEntry {
    #[unsafe_ignore_trace]
    memory: Memory,
    buffer: JsArrayBuffer,
}

#[derive(Clone, Copy)]
enum ErrorKind {
    Compile,
    Link,
    Runtime,
}

/// What identifies an item of the store, as `wasmi` has no comparison for that
fn identity(item: &impl std::fmt::Debug) -> String {
    format!("{item:?}")
}

impl State {
    fn new() -> Self {
        let mut config = Config::default();
        // Each call from WebAssembly to JavaScript and back takes native stack, but these don't.
        config.set_max_recursion_depth(10_000);
        let engine = Engine::new(&config);
        Self {
            store: Rc::new(RefCell::new(Store::new(&engine, ()))),
            modules: RefCell::default(),
            externs: RefCell::default(),
            known: RefCell::default(),
            functions: GcRefCell::default(),
            values: GcRefCell::default(),
            funcs: GcRefCell::default(),
            references: GcRefCell::default(),
            buffers: GcRefCell::default(),
            errors: GcRefCell::default(),
            pending_start: RefCell::default(),
        }
    }

    fn engine(&self) -> Engine {
        self.store.borrow().engine().clone()
    }

    fn error(&self, kind: ErrorKind, message: &str, context: &mut Context) -> JsError {
        let constructor = self.errors.borrow().get(kind as usize).cloned();
        let error = constructor.and_then(|c| {
            c.construct(&[JsString::from(message).into()], None, context)
                .ok()
        });
        match error {
            Some(error) => JsError::from_opaque(error.into()),
            None => JsNativeError::error()
                .with_message(message.to_string())
                .into(),
        }
    }

    /// The error for something that went wrong while running `WebAssembly`
    fn trap(&self, error: &wasmi::Error, context: &mut Context) -> JsError {
        if error.as_trap_code() == Some(wasmi::TrapCode::StackOverflow) {
            return JsNativeError::range()
                .with_message("Maximum call stack size exceeded")
                .into();
        }
        self.error(ErrorKind::Runtime, &error.to_string(), context)
    }

    fn module(&self, id: &JsValue) -> JsResult<CompiledModule> {
        let modules = self.modules.borrow();
        let index = index_of(id);
        index
            .and_then(|index| modules.get(index).cloned())
            .ok_or_else(|| JsNativeError::typ().with_message("unknown module").into())
    }

    fn item(&self, id: &JsValue) -> JsResult<Extern> {
        let externs = self.externs.borrow();
        let index = index_of(id);
        index
            .and_then(|index| externs.get(index).copied())
            .ok_or_else(|| JsNativeError::typ().with_message("unknown object").into())
    }

    /// The number of a memory, table or global, which stays the same.
    fn number_of(&self, item: Extern) -> usize {
        let mut externs = self.externs.borrow_mut();
        *self
            .known
            .borrow_mut()
            .entry(identity(&item))
            .or_insert_with(|| {
                externs.push(item);
                externs.len() - 1
            })
    }

    fn keep_value(&self, value: JsValue) -> usize {
        let mut values = self.values.borrow_mut();
        values.push(value);
        values.len() - 1
    }

    /// Give the buffers of memories access to them again after `WebAssembly` has run. Buffers of
    /// memories that have grown are detached.
    fn refresh_buffers(&self) {
        let mut buffers = self.buffers.borrow_mut();
        if buffers.is_empty() {
            return;
        }
        buffers.retain(|entry| {
            let memory = self.memory_of(entry.memory);
            let is_same_size = memory.1 == entry.buffer.byte_length();
            let (ptr, len) = memory;
            let owner: Rc<dyn Any> = self.store.clone();
            // SAFETY: The store owns the memory, and only accesses it while WebAssembly runs or
            // while a memory is grown, after both of which this is called. The pointer is
            // aligned, as `buffer_of` made sure of that.
            unsafe {
                entry
                    .buffer
                    .set_external(is_same_size.then_some((ptr, len, owner)));
            }
            is_same_size
        });
    }

    fn memory_of(&self, memory: Memory) -> (NonNull<u8>, usize) {
        let mut store = self.store.borrow_mut();
        let data = memory.data_mut(&mut *store);
        if data.is_empty() {
            // Unlike that of an empty slice, this one is aligned.
            return (NonNull::<u64>::dangling().cast(), 0);
        }
        let len = data.len();
        (NonNull::from(data).cast(), len)
    }

    /// The `ArrayBuffer` that gives access to a memory
    fn buffer_of(&self, memory: Memory, context: &mut Context) -> JsResult<JsArrayBuffer> {
        let key = identity(&memory);
        let known = self
            .buffers
            .borrow()
            .iter()
            .find(|entry| identity(&entry.memory) == key)
            .map(|entry| entry.buffer.clone());
        if let Some(buffer) = known {
            return Ok(buffer);
        }
        let (ptr, len) = self.memory_of(memory);
        if !ptr.cast::<u64>().is_aligned() {
            // Allocators align anything of the size of a page to more than that.
            return Err(JsNativeError::range()
                .with_message("the memory is not aligned")
                .into());
        }
        let owner: Rc<dyn Any> = self.store.clone();
        let detach_key = js_string!("WebAssembly.Memory").into();
        // SAFETY: See `refresh_buffers`, which updates the buffer from now on.
        let buffer = unsafe { JsArrayBuffer::from_external(ptr, len, owner, detach_key, context) };
        self.buffers.borrow_mut().push(BufferEntry {
            memory,
            buffer: buffer.clone(),
        });
        Ok(buffer)
    }

    /// Convert a JavaScript value to one of the type `ty`.
    fn to_wasm(&self, value: &JsValue, ty: ValType, context: &mut Context) -> JsResult<Val> {
        Ok(match ty {
            ValType::I32 => Val::I32(value.to_i32(context)?),
            ValType::I64 => Val::I64(value.to_big_int64(context)?),
            #[allow(clippy::cast_possible_truncation)]
            ValType::F32 => Val::F32((value.to_number(context)? as f32).into()),
            ValType::F64 => Val::F64(value.to_number(context)?.into()),
            ValType::V128 => {
                return Err(JsNativeError::typ()
                    .with_message("v128 values can't be passed to or from JavaScript")
                    .into());
            }
            ValType::FuncRef => Val::FuncRef(self.to_func(value)?),
            ValType::ExternRef => Val::ExternRef(self.to_externref(value)),
        })
    }

    fn to_func(&self, value: &JsValue) -> JsResult<Nullable<Func>> {
        if value.is_null() {
            return Ok(Nullable::Null);
        }
        value
            .as_object()
            .and_then(|object| self.func_of(&object))
            .map(Nullable::Val)
            .ok_or_else(|| {
                JsNativeError::typ()
                    .with_message("the value must be null or a function of a WebAssembly module")
                    .into()
            })
    }

    /// The function of a module that `object` calls, if it does
    fn func_of(&self, object: &JsObject) -> Option<Func> {
        self.funcs.borrow().get(object).map(|handle| handle.0)
    }

    fn to_externref(&self, value: &JsValue) -> Nullable<ExternRef> {
        if value.is_null() {
            return Nullable::Null;
        }
        if let Some(handle) = self.references.borrow().get(value) {
            return Nullable::Val(handle.0);
        }
        let index = self.keep_value(value.clone());
        let reference = ExternRef::new(&mut *self.store.borrow_mut(), index);
        // The map can't tell zero from negative zero.
        if value.as_number() != Some(0.0) {
            let handle = ReferenceHandle(reference);
            self.references.borrow_mut().insert(value.clone(), handle);
        }
        Nullable::Val(reference)
    }

    fn to_js(this: &Gc<Self>, value: &Val, context: &mut Context) -> JsResult<JsValue> {
        Ok(match value {
            Val::I32(value) => (*value).into(),
            Val::I64(value) => JsBigInt::from(*value).into(),
            Val::F32(value) => f64::from(f32::from(*value)).into(),
            Val::F64(value) => f64::from(*value).into(),
            Val::V128(_) => {
                return Err(JsNativeError::typ()
                    .with_message("v128 values can't be passed to or from JavaScript")
                    .into());
            }
            Val::FuncRef(Nullable::Null) | Val::ExternRef(Nullable::Null) => JsValue::null(),
            Val::FuncRef(Nullable::Val(func)) => {
                Self::function_object(this, *func, None, context).into()
            }
            Val::ExternRef(Nullable::Val(value)) => {
                let store = this.store.borrow();
                let index = value.data(store.as_context()).downcast_ref::<usize>();
                let values = this.values.borrow();
                index
                    .and_then(|index| values.get(*index).cloned())
                    .unwrap_or_default()
            }
        })
    }

    /// The function object for a function of a module, which stays the same.
    ///
    /// `number` is the index of the function in its module, if known, which is its name.
    fn function_object(
        this: &Gc<Self>,
        func: Func,
        number: Option<u32>,
        context: &mut Context,
    ) -> JsObject {
        let key = identity(&func);
        if let Some(&index) = this.known.borrow().get(&key) {
            return this.functions.borrow()[index].clone();
        }
        let ty = func.ty(&*this.store.borrow());
        let index = this.functions.borrow().len();
        let name = number.map_or_else(|| index.to_string(), |number| number.to_string());
        let captures = Captures {
            state: this.clone(),
            func,
            ty: ty.clone(),
        };
        let object: JsObject = FunctionObjectBuilder::new(
            context.realm(),
            NativeFunction::from_copy_closure_with_captures(
                |_, args, captures: &Captures, context| {
                    Self::call(&captures.state, captures.func, &captures.ty, args, context)
                },
                captures,
            ),
        )
        .name(JsString::from(name.as_str()))
        .length(ty.params().len())
        .build()
        .into();
        this.functions.borrow_mut().push(object.clone());
        let handle = FuncHandle(func);
        this.funcs.borrow_mut().insert(object.clone(), handle);
        this.known.borrow_mut().insert(key, index);
        object
    }

    /// Call a function of a module with values from JavaScript.
    fn call(
        this: &Gc<Self>,
        func: Func,
        ty: &FuncType,
        args: &[JsValue],
        context: &mut Context,
    ) -> JsResult<JsValue> {
        let params = ty.params().iter().enumerate();
        let inputs: Vec<Val> = params
            .map(|(index, ty)| this.to_wasm(args.get_or_undefined(index), *ty, context))
            .collect::<JsResult<_>>()?;
        let mut outputs: Vec<Val> = ty
            .results()
            .iter()
            .map(|ty| Val::default_for_ty(*ty))
            .collect();

        // The store isn't borrowed while JavaScript runs, which may call WebAssembly itself.
        let mut call = func.call_resumable(&mut *this.store.borrow_mut(), &inputs, &mut outputs);
        this.refresh_buffers();
        loop {
            let paused = match call {
                Ok(ResumableCall::Finished) => break,
                Ok(ResumableCall::HostTrap(paused)) => paused,
                Ok(ResumableCall::OutOfFuel(_)) => {
                    return Err(this.error(ErrorKind::Runtime, "out of fuel", context));
                }
                // An imported function that is exported again has nothing to pause.
                Err(error) => match error.downcast_ref::<HostCall>().cloned() {
                    Some(HostCall { callee, args }) => {
                        outputs = Self::call_import(this, callee, &args, ty.results(), context)?;
                        break;
                    }
                    None => return Err(this.trap(&error, context)),
                },
            };
            let Some(HostCall { callee, args }) = paused.host_error().downcast_ref().cloned()
            else {
                return Err(this.trap(&paused.into_host_error(), context));
            };
            let result_types = paused.host_func().ty(&*this.store.borrow());
            let results = Self::call_import(this, callee, &args, result_types.results(), context)?;
            call = paused.resume(&mut *this.store.borrow_mut(), &results, &mut outputs);
            this.refresh_buffers();
        }

        match outputs.as_slice() {
            [] => Ok(JsValue::undefined()),
            [value] => Self::to_js(this, value, context),
            values => {
                let values = values
                    .iter()
                    .map(|value| Self::to_js(this, value, context))
                    .collect::<JsResult<Vec<_>>>()?;
                Ok(JsArray::from_iter(values, context).into())
            }
        }
    }

    /// Call an imported JavaScript function with values from `WebAssembly`.
    fn call_import(
        this: &Gc<Self>,
        callee: usize,
        args: &[Val],
        results: &[ValType],
        context: &mut Context,
    ) -> JsResult<Vec<Val>> {
        let args = args
            .iter()
            .map(|value| Self::to_js(this, value, context))
            .collect::<JsResult<Vec<_>>>()?;
        let callee = this.values.borrow()[callee].clone();
        let callee = callee.as_object().ok_or_else(JsNativeError::typ)?;
        let value = callee.call(&JsValue::undefined(), &args, context)?;
        match results {
            [] => Ok(Vec::new()),
            [ty] => Ok(vec![this.to_wasm(&value, *ty, context)?]),
            types => {
                let object = value.as_object().ok_or_else(|| {
                    JsNativeError::typ().with_message("the function must return an iterable")
                })?;
                let array = context
                    .intrinsics()
                    .constructors()
                    .array()
                    .constructor()
                    .get(js_string!("from"), context)?
                    .as_object()
                    .ok_or_else(JsNativeError::typ)?
                    .call(&JsValue::undefined(), &[object.into()], context)?;
                let array = JsArray::from_object(array.to_object(context)?)?;
                if array.length(context)? != types.len() as u64 {
                    return Err(JsNativeError::typ()
                        .with_message("the function returned a wrong number of values")
                        .into());
                }
                (0u64..)
                    .zip(types)
                    .map(|(index, ty)| {
                        let value = array.get(index, context)?;
                        this.to_wasm(&value, *ty, context)
                    })
                    .collect()
            }
        }
    }

    /// The function to import for a JavaScript function
    fn import_function(&self, object: &JsObject, ty: &FuncType) -> Func {
        if let Some(func) = self.func_of(object) {
            return func;
        }
        let callee = self.keep_value(object.clone().into());
        let mut store = self.store.borrow_mut();
        Func::new(&mut *store, ty.clone(), move |_, args, _| {
            Err(wasmi::Error::host(HostCall {
                callee,
                args: args.to_vec(),
            }))
        })
    }

    fn to_ref(&self, value: &JsValue, ty: RefType) -> JsResult<Ref> {
        Ok(match ty {
            RefType::Func => Ref::Func(self.to_func(value)?),
            RefType::Extern => Ref::Extern(self.to_externref(value)),
        })
    }
}

/// What the function object for a function of a module knows
#[derive(Trace, Finalize)]
struct Captures {
    state: Gc<State>,
    #[unsafe_ignore_trace]
    func: Func,
    #[unsafe_ignore_trace]
    ty: FuncType,
}

fn index_of(value: &JsValue) -> Option<usize> {
    let number = value.as_number()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (number >= 0.0).then_some(number as usize)
}

fn size_of(value: &JsValue) -> u64 {
    index_of(value).unwrap_or(0) as u64
}

fn kind_of(ty: &ExternType) -> &'static str {
    match ty {
        ExternType::Func(_) => "function",
        ExternType::Table(_) => "table",
        ExternType::Memory(_) => "memory",
        ExternType::Global(_) => "global",
    }
}

/// The positions of the imports in `module.imports()`, given the kinds that they have in order
fn import_order(module: &Module, kinds: &[u8]) -> Rc<[usize]> {
    let mut positions: [Vec<usize>; 4] = Default::default();
    for (position, import) in module.imports().enumerate() {
        let kind = match import.ty() {
            ExternType::Func(_) => binary::FUNCTION,
            ExternType::Table(_) => binary::TABLE,
            ExternType::Memory(_) => binary::MEMORY,
            ExternType::Global(_) => binary::GLOBAL,
        };
        positions[usize::from(kind)].push(position);
    }
    let len = module.imports().count();
    let mut positions = positions.map(Vec::into_iter);
    let order: Rc<[usize]> = kinds
        .iter()
        .filter_map(|kind| positions.get_mut(usize::from(*kind))?.next())
        .collect();
    if order.len() == len {
        order
    } else {
        (0..len).collect()
    }
}

fn js_strings<const N: usize>(strings: [&str; N], context: &mut Context) -> JsValue {
    JsArray::from_iter(strings.map(|s| JsString::from(s).into()), context).into()
}

type Primitive = fn(&Gc<State>, &[JsValue], &mut Context) -> JsResult<JsValue>;

/// The functions that `api.js` is built on
const PRIMITIVES: &[(&str, Primitive)] = &[
    ("setErrors", |state, args, _| {
        let errors = args.iter().filter_map(JsValue::as_object).collect();
        *state.errors.borrow_mut() = errors;
        Ok(JsValue::undefined())
    }),
    ("validate", |state, args, _| {
        let bytes = bytes_of(args.get_or_undefined(0))?;
        Ok(Module::validate(&state.engine(), &bytes).is_ok().into())
    }),
    ("compile", |state, args, context| {
        let bytes = bytes_of(args.get_or_undefined(0))?;
        let engine = state.engine();
        let compiled = Module::validate(&engine, &bytes).and_then(|()| {
            let with_start = binary::export_start_function(&bytes);
            Module::new(&engine, with_start.as_deref().unwrap_or(&bytes))
        });
        let module = compiled.map_err(|error| {
            let message = format!("WebAssembly.Module(): {error}");
            state.error(ErrorKind::Compile, &message, context)
        })?;
        let imports = import_order(&module, &binary::import_kinds(&bytes).unwrap_or_default());
        let exports = binary::exports(&bytes)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(name, index)| {
                let ty = module.get_export(&name)?;
                Some((name, index, ty))
            })
            .collect();
        let mut modules = state.modules.borrow_mut();
        modules.push(CompiledModule {
            module,
            imports,
            exports,
        });
        Ok((modules.len() - 1).into())
    }),
    ("exports", |state, args, context| {
        let module = state.module(args.get_or_undefined(0))?;
        let exports: Vec<_> = module
            .exports
            .iter()
            .map(|(name, _, ty)| js_strings([name, kind_of(ty)], context))
            .collect();
        Ok(JsArray::from_iter(exports, context).into())
    }),
    ("imports", |state, args, context| {
        let CompiledModule {
            module, imports, ..
        } = state.module(args.get_or_undefined(0))?;
        let all: Vec<_> = module.imports().collect();
        let imports: Vec<_> = imports
            .iter()
            .map(|position| {
                let import = &all[*position];
                let strings = [import.module(), import.name(), kind_of(import.ty())];
                js_strings(strings, context)
            })
            .collect();
        Ok(JsArray::from_iter(imports, context).into())
    }),
    ("customSections", |state, args, context| {
        let CompiledModule { module, .. } = state.module(args.get_or_undefined(0))?;
        let name = args.get_or_undefined(1).to_string(context)?;
        let mut sections = Vec::new();
        for section in module.custom_sections() {
            if name == section.name() {
                let data = boa_engine::object::builtins::AlignedVec::from_slice(0, section.data());
                sections.push(JsArrayBuffer::from_byte_block(data, context)?.into());
            }
        }
        Ok(JsArray::from_iter(sections, context).into())
    }),
    ("instantiate", instantiate),
    ("start", |state, _, context| {
        let start = state.pending_start.borrow_mut().take();
        if let Some(start) = start {
            let ty = start.ty(&*state.store.borrow());
            State::call(state, start, &ty, &[], context)?;
        }
        Ok(JsValue::undefined())
    }),
    ("memoryNew", |state, args, _| {
        let mut ty = MemoryType::builder();
        ty.min(size_of(args.get_or_undefined(0)))
            .max(index_of(args.get_or_undefined(1)).map(|max| max as u64));
        let memory = ty
            .build()
            .map_err(wasmi::Error::from)
            .and_then(|ty| Memory::new(&mut *state.store.borrow_mut(), ty));
        let memory =
            memory.map_err(|error| JsNativeError::range().with_message(error.to_string()))?;
        Ok(state.number_of(Extern::Memory(memory)).into())
    }),
    ("memoryBuffer", |state, args, context| {
        let memory = memory_at(state, args.get_or_undefined(0))?;
        Ok(state.buffer_of(memory, context)?.into())
    }),
    ("memoryGrow", |state, args, _| {
        let memory = memory_at(state, args.get_or_undefined(0))?;
        let delta = size_of(args.get_or_undefined(1));
        let previous = memory.grow(&mut *state.store.borrow_mut(), delta);
        if previous.is_ok() {
            // Even growing by nothing detaches the buffer.
            let key = identity(&memory);
            state.buffers.borrow_mut().retain(|entry| {
                let is_other = identity(&entry.memory) != key;
                if !is_other {
                    // SAFETY: There is no memory any more.
                    unsafe { entry.buffer.set_external(None) };
                }
                is_other
            });
        }
        state.refresh_buffers();
        let previous =
            previous.map_err(|error| JsNativeError::range().with_message(error.to_string()))?;
        Ok(previous.into())
    }),
    ("tableNew", |state, args, _| {
        let element = if args.get_or_undefined(0).to_boolean() {
            RefType::Extern
        } else {
            RefType::Func
        };
        let minimum = size_of(args.get_or_undefined(1));
        let maximum = index_of(args.get_or_undefined(2)).map(|max| max as u64);
        #[allow(clippy::cast_possible_truncation)]
        let ty = TableType::new(element, minimum as u32, maximum.map(|max| max as u32));
        let initial = state.to_ref(args.get_or_undefined(3), element)?;
        let table = Table::new(&mut *state.store.borrow_mut(), ty, initial)
            .map_err(|error| JsNativeError::range().with_message(error.to_string()))?;
        Ok(state.number_of(Extern::Table(table)).into())
    }),
    ("tableLength", |state, args, _| {
        let table = table_at(state, args.get_or_undefined(0))?;
        Ok(table.size(&*state.store.borrow()).into())
    }),
    ("tableGet", |state, args, context| {
        let table = table_at(state, args.get_or_undefined(0))?;
        let index = size_of(args.get_or_undefined(1));
        let value = table.get(&*state.store.borrow(), index);
        let value = value.ok_or_else(|| JsNativeError::range().with_message("no such element"))?;
        State::to_js(state, &Val::from(value), context)
    }),
    ("tableSet", |state, args, _| {
        let table = table_at(state, args.get_or_undefined(0))?;
        let element = table.ty(&*state.store.borrow()).element();
        let value = table_value(state, args, 2, element)?;
        let index = size_of(args.get_or_undefined(1));
        let result = table.set(&mut *state.store.borrow_mut(), index, value);
        result.map_err(|error| JsNativeError::range().with_message(error.to_string()))?;
        Ok(JsValue::undefined())
    }),
    ("tableGrow", |state, args, _| {
        let table = table_at(state, args.get_or_undefined(0))?;
        let element = table.ty(&*state.store.borrow()).element();
        let value = table_value(state, args, 2, element)?;
        let delta = size_of(args.get_or_undefined(1));
        let previous = table.grow(&mut *state.store.borrow_mut(), delta, value);
        let previous =
            previous.map_err(|error| JsNativeError::range().with_message(error.to_string()))?;
        Ok(previous.into())
    }),
    ("globalNew", |state, args, context| {
        let ty = args.get_or_undefined(0).to_string(context)?;
        let ty = match ty.to_std_string_lossy().as_str() {
            "i32" => ValType::I32,
            "i64" => ValType::I64,
            "f32" => ValType::F32,
            "f64" => ValType::F64,
            "anyfunc" | "funcref" => ValType::FuncRef,
            "externref" => ValType::ExternRef,
            _ => {
                return Err(JsNativeError::typ()
                    .with_message("unknown type of a global")
                    .into());
            }
        };
        let mutability = if args.get_or_undefined(1).to_boolean() {
            Mutability::Var
        } else {
            Mutability::Const
        };
        let is_missing = args.get_or_undefined(3).to_boolean();
        let value = if is_missing && ty != ValType::ExternRef {
            Val::default_for_ty(ty)
        } else {
            state.to_wasm(args.get_or_undefined(2), ty, context)?
        };
        let global = Global::new(&mut *state.store.borrow_mut(), value, mutability);
        Ok(state.number_of(Extern::Global(global)).into())
    }),
    ("globalGet", |state, args, context| {
        let global = global_at(state, args.get_or_undefined(0))?;
        let value = global.get(&*state.store.borrow());
        State::to_js(state, &value, context)
    }),
    ("globalSet", |state, args, context| {
        let global = global_at(state, args.get_or_undefined(0))?;
        let ty = global.ty(&*state.store.borrow());
        if ty.mutability().is_const() {
            return Err(JsNativeError::typ()
                .with_message("the global is immutable")
                .into());
        }
        let value = state.to_wasm(args.get_or_undefined(1), ty.content(), context)?;
        let result = global.set(&mut *state.store.borrow_mut(), value);
        result.map_err(|error| JsNativeError::typ().with_message(error.to_string()))?;
        Ok(JsValue::undefined())
    }),
];

fn wrong_kind() -> JsError {
    JsNativeError::typ()
        .with_message("wrong kind of object")
        .into()
}

fn memory_at(state: &State, id: &JsValue) -> JsResult<Memory> {
    state.item(id)?.into_memory().ok_or_else(wrong_kind)
}

fn table_at(state: &State, id: &JsValue) -> JsResult<Table> {
    state.item(id)?.into_table().ok_or_else(wrong_kind)
}

fn global_at(state: &State, id: &JsValue) -> JsResult<Global> {
    state.item(id)?.into_global().ok_or_else(wrong_kind)
}

/// The value for the elements of a table at `args[index]`, where the next argument tells whether
/// it was left out
fn table_value(state: &State, args: &[JsValue], index: usize, ty: RefType) -> JsResult<Ref> {
    let is_missing = args.get_or_undefined(index + 1).to_boolean();
    if is_missing && ty == RefType::Func {
        return Ok(Ref::null(ty));
    }
    state.to_ref(args.get_or_undefined(index), ty)
}

fn bytes_of(value: &JsValue) -> JsResult<Vec<u8>> {
    let buffer = value.as_object().ok_or_else(JsNativeError::typ)?;
    let buffer = JsArrayBuffer::from_object(buffer)?;
    buffer.to_vec().ok_or_else(|| {
        JsNativeError::typ()
            .with_message("the buffer is detached")
            .into()
    })
}

/// `instantiate(module, imports)`: imports are functions, numbers for immutable globals or
/// arrays with the number of another item. Returns `[name, kind, function or number]` for each
/// export.
fn instantiate(state: &Gc<State>, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let CompiledModule {
        module,
        imports: order,
        exports,
    } = state.module(args.get_or_undefined(0))?;
    let values = args.get_or_undefined(1).to_object(context)?;
    let mut imports = Vec::new();
    for (position, import) in module.imports().enumerate() {
        let index = order.iter().position(|other| *other == position);
        let value = values.get(index.unwrap_or(position) as u64, context)?;
        let item = match (import.ty(), value.as_object()) {
            (ExternType::Func(ty), Some(object)) => state.import_function(&object, ty).into(),
            (_, Some(object)) if object.is_array() => state.item(&object.get(0, context)?)?,
            (ExternType::Global(ty), _) => {
                let is_number = match ty.content() {
                    ValType::I64 => value.is_bigint(),
                    ValType::I32 | ValType::F32 | ValType::F64 => value.is_number(),
                    _ => true,
                };
                if ty.mutability().is_mut() || !is_number {
                    let message = format!(
                        "Import \"{}\" \"{}\": a WebAssembly global of the right type is required",
                        import.module(),
                        import.name()
                    );
                    return Err(state.error(ErrorKind::Link, &message, context));
                }
                let value = state.to_wasm(&value, ty.content(), context)?;
                Global::new(&mut *state.store.borrow_mut(), value, Mutability::Const).into()
            }
            _ => return Err(wrong_kind()),
        };
        imports.push(item);
    }

    let instance = Instance::new(&mut *state.store.borrow_mut(), &module, &imports);
    // Its data may have been written to an imported memory.
    state.refresh_buffers();
    let instance = instance.map_err(|error| {
        if error.as_trap_code().is_some() {
            state.trap(&error, context)
        } else {
            let message = format!("WebAssembly.Instance(): {error}");
            state.error(ErrorKind::Link, &message, context)
        }
    })?;

    let store = state.store.clone();
    let item_of = |name: &str| instance.get_export(&*store.borrow(), name);
    *state.pending_start.borrow_mut() = item_of(binary::START_EXPORT).and_then(Extern::into_func);
    let mut result = Vec::new();
    for (name, index, ty) in &*exports {
        let value: JsValue = match item_of(name) {
            Some(Extern::Func(func)) => {
                State::function_object(state, func, Some(*index), context).into()
            }
            Some(item) => state.number_of(item).into(),
            None => continue,
        };
        let entry = [
            JsString::from(name.as_str()).into(),
            JsString::from(kind_of(ty)).into(),
            value,
        ];
        result.push(JsArray::from_iter(entry, context).into());
    }
    Ok(JsArray::from_iter(result, context).into())
}

#[derive(Trace, Finalize)]
struct PrimitiveCaptures {
    state: Gc<State>,
    #[unsafe_ignore_trace]
    primitive: Primitive,
}

fn create_namespace(context: &mut Context) -> JsResult<JsValue> {
    let state = Gc::new(State::new());
    let native = JsObject::with_null_proto();
    for (name, primitive) in PRIMITIVES {
        let captures = PrimitiveCaptures {
            state: state.clone(),
            primitive: *primitive,
        };
        let function = NativeFunction::from_copy_closure_with_captures(
            |_, args, captures: &PrimitiveCaptures, context| {
                (captures.primitive)(&captures.state, args, context)
            },
            captures,
        );
        let function = function.to_js_function(context.realm());
        native.set(JsString::from(*name), function, true, context)?;
    }
    let api = context.eval(Source::from_bytes(include_str!("api.js")))?;
    let api = api.as_object().ok_or_else(JsNativeError::typ)?;
    api.call(&JsValue::undefined(), &[native.into()], context)
}

/// Register the `WebAssembly` namespace in the global object.
///
/// # Errors
///
/// If the property can't be defined.
pub fn register(context: &mut Context) -> JsResult<()> {
    let name = js_string!("WebAssembly");
    let define = |value: JsValue, context: &mut Context| {
        let property = PropertyDescriptor::builder()
            .value(value)
            .writable(true)
            .enumerable(false)
            .configurable(true);
        context.global_object().define_property_or_throw(
            js_string!("WebAssembly"),
            property,
            context,
        )
    };
    let get = NativeFunction::from_copy_closure(move |_, _, context| {
        let namespace = create_namespace(context)?;
        define(namespace.clone(), context)?;
        Ok(namespace)
    });
    let set = NativeFunction::from_copy_closure(move |_, args, context| {
        define(args.get_or_undefined(0).clone(), context)?;
        Ok(JsValue::undefined())
    });
    let property = PropertyDescriptor::builder()
        .get(get.to_js_function(context.realm()))
        .set(set.to_js_function(context.realm()))
        .enumerable(false)
        .configurable(true);
    context
        .global_object()
        .define_property_or_throw(name, property, context)?;
    Ok(())
}
