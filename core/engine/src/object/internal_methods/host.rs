//! Objects with properties that the host computes, such as the `NodeList` of browsers.

use super::{
    InternalMethodPropertyContext, InternalObjectMethods, ORDINARY_INTERNAL_METHODS,
    ordinary_define_own_property, ordinary_delete, ordinary_get_own_property,
    ordinary_own_property_keys, ordinary_set, ordinary_try_get,
};
use crate::{
    Context, JsResult, JsValue,
    object::{JsData, JsObject, shape::slot::SlotAttributes},
    property::{CompletePropertyDescriptor, PropertyDescriptor, PropertyKey},
};

/// A property that the host computes
#[derive(Debug, Clone)]
pub struct HostProperty {
    /// The value of the property
    pub value: JsValue,
    /// Whether scripts can assign to it, which [`HostProperties::set`] has to handle
    pub writable: bool,
    /// Whether it shows up in loops over the properties
    pub enumerable: bool,
}

/// Data of an object that has properties the host computes, as the [legacy platform objects] of
/// browsers do.
///
/// Properties with integer keys are always up to the host. Other keys only are if neither the
/// object nor its prototypes have the property, so that methods keep working and stay fast.
///
/// Use [`InternalObjectMethods::with_host_properties`] as the [`JsData::internal_methods`].
///
/// [legacy platform objects]: https://webidl.spec.whatwg.org/#legacy-platform-object
pub trait HostProperties: JsData {
    /// Look up a property.
    ///
    /// # Errors
    /// Whatever goes wrong is thrown.
    fn get(
        object: &JsObject,
        key: &PropertyKey,
        context: &mut Context,
    ) -> JsResult<Option<HostProperty>>;

    /// Assign to a property. Returns `None` if the host doesn't handle it.
    ///
    /// # Errors
    /// Whatever goes wrong is thrown.
    fn set(
        _object: &JsObject,
        _key: &PropertyKey,
        _value: &JsValue,
        _context: &mut Context,
    ) -> JsResult<Option<bool>> {
        Ok(None)
    }

    /// The keys of the properties that the host computes
    ///
    /// # Errors
    /// Whatever goes wrong is thrown.
    fn keys(object: &JsObject, context: &mut Context) -> JsResult<Vec<PropertyKey>>;
}

impl InternalObjectMethods {
    /// The internal methods of objects with properties that the host computes
    #[must_use]
    pub const fn with_host_properties<T: HostProperties>() -> Self {
        Self {
            __get_own_property__: get_own_property::<T>,
            __define_own_property__: define_own_property,
            __has_property__: has_property::<T>,
            __try_get__: try_get::<T>,
            __get__: get::<T>,
            __set__: set::<T>,
            __delete__: delete::<T>,
            __own_property_keys__: own_property_keys::<T>,
            ..ORDINARY_INTERNAL_METHODS
        }
    }
}

fn get_own_property<T: HostProperties>(
    obj: &JsObject,
    key: &PropertyKey,
    context: &mut InternalMethodPropertyContext<'_>,
) -> JsResult<Option<CompletePropertyDescriptor>> {
    if !matches!(key, PropertyKey::Index(_)) {
        let own = ordinary_get_own_property(obj, key, context)?;
        if own.is_some() {
            return Ok(own);
        }
        if let Some(parent) = obj.prototype()
            && parent.__has_property__(key, &mut InternalMethodPropertyContext::new(context))?
        {
            return Ok(None);
        }
    }
    context.slot().attributes |= SlotAttributes::NOT_CACHEABLE;
    let property = T::get(obj, key, context)?;
    Ok(property.map(|property| CompletePropertyDescriptor::Data {
        value: property.value,
        writable: property.writable,
        enumerable: property.enumerable,
        configurable: true,
    }))
}

fn define_own_property(
    obj: &JsObject,
    key: &PropertyKey,
    desc: PropertyDescriptor,
    context: &mut InternalMethodPropertyContext<'_>,
) -> JsResult<bool> {
    if matches!(key, PropertyKey::Index(_)) {
        return Ok(false);
    }
    ordinary_define_own_property(obj, key, desc, context)
}

fn has_property<T: HostProperties>(
    obj: &JsObject,
    key: &PropertyKey,
    context: &mut InternalMethodPropertyContext<'_>,
) -> JsResult<bool> {
    if !matches!(key, PropertyKey::Index(_)) {
        if ordinary_get_own_property(obj, key, context)?.is_some() {
            return Ok(true);
        }
        if let Some(parent) = obj.prototype()
            && parent.__has_property__(key, &mut InternalMethodPropertyContext::new(context))?
        {
            context.slot().attributes |= SlotAttributes::NOT_CACHEABLE;
            return Ok(true);
        }
    }
    context.slot().attributes |= SlotAttributes::NOT_CACHEABLE;
    Ok(T::get(obj, key, context)?.is_some())
}

fn try_get<T: HostProperties>(
    obj: &JsObject,
    key: &PropertyKey,
    receiver: JsValue,
    context: &mut InternalMethodPropertyContext<'_>,
) -> JsResult<Option<JsValue>> {
    if !matches!(key, PropertyKey::Index(_)) {
        // This only finds what the host computes last, after the prototypes.
        let has_own = ordinary_get_own_property(obj, key, context)?.is_some();
        let found = if has_own {
            ordinary_try_get(obj, key, receiver, context)?
        } else if let Some(parent) = obj.prototype() {
            context.slot().set_not_cacheable_if_already_prototype();
            context.slot().attributes |= SlotAttributes::PROTOTYPE;
            parent.__try_get__(key, receiver, context)?
        } else {
            None
        };
        if found.is_some() {
            return Ok(found);
        }
    }
    context.slot().attributes |= SlotAttributes::NOT_CACHEABLE;
    Ok(T::get(obj, key, context)?.map(|property| property.value))
}

fn get<T: HostProperties>(
    obj: &JsObject,
    key: &PropertyKey,
    receiver: JsValue,
    context: &mut InternalMethodPropertyContext<'_>,
) -> JsResult<JsValue> {
    Ok(try_get::<T>(obj, key, receiver, context)?.unwrap_or_default())
}

fn set<T: HostProperties>(
    obj: &JsObject,
    key: PropertyKey,
    value: JsValue,
    receiver: JsValue,
    context: &mut InternalMethodPropertyContext<'_>,
) -> JsResult<bool> {
    let is_receiver = receiver
        .as_object()
        .is_some_and(|receiver| JsObject::equals(obj, &receiver));
    if is_receiver && let Some(done) = T::set(obj, &key, &value, context)? {
        context.slot().attributes |= SlotAttributes::NOT_CACHEABLE;
        return Ok(done);
    }
    if is_receiver && matches!(key, PropertyKey::Index(_)) {
        context.slot().attributes |= SlotAttributes::NOT_CACHEABLE;
        return Ok(false);
    }
    ordinary_set(obj, key, value, receiver, context)
}

fn delete<T: HostProperties>(
    obj: &JsObject,
    key: &PropertyKey,
    context: &mut InternalMethodPropertyContext<'_>,
) -> JsResult<bool> {
    if matches!(key, PropertyKey::Index(_)) {
        return Ok(T::get(obj, key, context)?.is_none());
    }
    ordinary_delete(obj, key, context)
}

fn own_property_keys<T: HostProperties>(
    obj: &JsObject,
    context: &mut Context,
) -> JsResult<Vec<PropertyKey>> {
    let mut keys = T::keys(obj, context)?;
    for key in ordinary_own_property_keys(obj, context)? {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Finalize, Source, Trace, js_string};

    #[derive(Debug, Trace, Finalize)]
    struct Squares {
        length: u32,
    }

    impl JsData for Squares {
        fn internal_methods(&self) -> &'static InternalObjectMethods {
            static METHODS: InternalObjectMethods =
                InternalObjectMethods::with_host_properties::<Squares>();
            &METHODS
        }
    }

    impl HostProperties for Squares {
        fn get(
            object: &JsObject,
            key: &PropertyKey,
            _: &mut Context,
        ) -> JsResult<Option<HostProperty>> {
            let length = object.downcast_ref::<Self>().map_or(0, |data| data.length);
            let value = match key {
                PropertyKey::Index(index) if index.get() < length => {
                    JsValue::from(index.get() * index.get())
                }
                PropertyKey::String(name) if *name == js_string!("last") => {
                    JsValue::from((length - 1) * (length - 1))
                }
                _ => return Ok(None),
            };
            Ok(Some(HostProperty {
                value,
                writable: false,
                enumerable: matches!(key, PropertyKey::Index(_)),
            }))
        }

        fn keys(object: &JsObject, _: &mut Context) -> JsResult<Vec<PropertyKey>> {
            let length = object.downcast_ref::<Self>().map_or(0, |data| data.length);
            Ok((0..length).map(PropertyKey::from).collect())
        }
    }

    #[test]
    fn host_computes_properties() {
        let context = &mut Context::default();
        let proto = context
            .eval(Source::from_bytes(
                "({ get length() { return 4; }, first() { return this[0]; } })",
            ))
            .unwrap()
            .as_object()
            .unwrap();
        let squares = JsObject::from_proto_and_data(Some(proto), Squares { length: 4 });
        context
            .register_global_property(
                js_string!("squares"),
                squares,
                crate::property::Attribute::all(),
            )
            .unwrap();
        for (source, expected) in [
            ("squares[3]", "9"),
            ("squares['2']", "4"),
            ("String(squares[4])", "undefined"),
            ("squares.last", "9"),
            ("squares.first()", "0"),
            ("[...Array.prototype.slice.call(squares)].join()", "0,1,4,9"),
            ("Object.keys(squares).join()", "0,1,2,3"),
            (
                "[3 in squares, 4 in squares, 'last' in squares, 'x' in squares].join()",
                "true,false,true,false",
            ),
            (
                "squares[0] = 5; squares.x = 1; [squares[0], squares.x].join()",
                "0,1",
            ),
            ("squares.last = 5; squares.last", "9"),
            (
                "let sum = 0; for (let i = 0; i < 1000; i++) sum += squares[i % 4] + squares.length + squares.last; sum",
                "16500",
            ),
            ("Object.getOwnPropertyDescriptor(squares, 1).value", "1"),
            ("Object.hasOwn(squares, 'first')", "false"),
            (
                "[delete squares[0], delete squares[9]].join()",
                "false,true",
            ),
        ] {
            let value = context.eval(Source::from_bytes(source)).unwrap();
            let value = value.to_string(context).unwrap().to_std_string_lossy();
            assert_eq!(value, expected, "{source}");
        }
    }
}
