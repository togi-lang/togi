//! The built-in collection methods (ADR-0024): what they store, what
//! they return, and what they hand to a callback.

use crate::ty::{Type, TypeData};

/// What the result of a built-in method may share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinResult {
  /// Nothing: a primitive, or a value that is new all the way down.
  New,
  /// The result is the receiver itself.
  Receiver,
  /// The result is an element of the receiver.
  Element,
  /// A new collection of the receiver's elements (and, for `concat`,
  /// of the elements of the arguments).
  Elements,
  /// A new collection of the elements of the receiver's elements, or
  /// anything below them when a depth was given.
  NestedElements,
  /// An iterator, which reads the receiver when it is advanced.
  Iterator,
  /// A new collection of the callback's results.
  CallbackResults,
  /// A new collection of the elements of the callback's results.
  CallbackElements,
  /// The callback's result or the initial value.
  Accumulator,
}

/// The arguments a built-in method calls its callback with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinCallback {
  /// `(element, index, receiver)`
  Item,
  /// `(element, element)`
  Compare,
  /// `(accumulator, element, index, receiver)`
  Reduce,
}

/// The sharing behaviour of one built-in method.
///
/// No built-in method keeps its receiver, and none keeps an argument
/// except by storing it in the receiver (see [`Self::stores_from`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuiltinMethod {
  /// What the result may share.
  pub result: BuiltinResult,
  /// The first argument that becomes an element of the receiver, with
  /// all that follow it; `None` when the method stores nothing.
  pub stores_from: Option<usize>,
  /// How the method calls its first argument, if that is a callback.
  pub callback: Option<BuiltinCallback>,
}

const fn returns(result: BuiltinResult) -> BuiltinMethod {
  BuiltinMethod {
    result,
    stores_from: None,
    callback: None,
  }
}

const fn stores(result: BuiltinResult, from: usize) -> BuiltinMethod {
  BuiltinMethod {
    result,
    stores_from: Some(from),
    callback: None,
  }
}

const fn calls(result: BuiltinResult, callback: BuiltinCallback) -> BuiltinMethod {
  BuiltinMethod {
    result,
    stores_from: None,
    callback: Some(callback),
  }
}

/// The behaviour of the built-in method `name` on a receiver of type
/// `receiver`.
///
/// `None` for a method outside the table, which must be treated like an
/// extern: it may keep its receiver and arguments and return them.
#[must_use]
pub fn builtin_method(receiver: &Type, name: &str) -> Option<BuiltinMethod> {
  use BuiltinCallback::{Compare, Item, Reduce};
  use BuiltinResult::{
    Accumulator,
    CallbackElements,
    CallbackResults,
    Element,
    Elements,
    Iterator,
    NestedElements,
    New,
    Receiver,
  };
  let is_map = receiver.is_js_map() || matches!(receiver.data(), TypeData::Map(..));
  let is_array = receiver.is_js_array() || matches!(receiver.data(), TypeData::Array(_));
  Some(match receiver.data() {
    _ if is_array => match name {
      "at" | "pop" | "shift" => returns(Element),
      "find" | "findLast" => calls(Element, Item),
      "slice" | "concat" | "toReversed" | "toJs" => returns(Elements),
      "filter" => calls(Elements, Item),
      "toSorted" => calls(Elements, Compare),
      "map" => calls(CallbackResults, Item),
      "flatMap" => calls(CallbackElements, Item),
      "flat" => returns(NestedElements),
      "reduce" | "reduceRight" => calls(Accumulator, Reduce),
      "forEach" | "some" | "every" | "findIndex" | "findLastIndex" => calls(New, Item),
      "includes" | "indexOf" | "join" => returns(New),
      "entries" | "keys" | "values" => returns(Iterator),
      "push" | "unshift" => stores(New, 0),
      "splice" => stores(Elements, 2),
      "fill" => stores(Receiver, 0),
      "sort" => calls(Receiver, Compare),
      "reverse" | "copyWithin" => returns(Receiver),
      _ => return None,
    },
    _ if is_map => match name {
      "get" => returns(Element),
      "set" => stores(Receiver, 0),
      "has" | "delete" | "clear" => returns(New),
      "keys" | "values" | "entries" => returns(Iterator),
      "toJs" => returns(Elements),
      _ => return None,
    },
    TypeData::Set(_) => match name {
      "add" => stores(Receiver, 0),
      "has" | "delete" | "clear" => returns(New),
      "keys" | "values" | "entries" => returns(Iterator),
      _ => return None,
    },
    TypeData::Str => match name {
      "split" => returns(New),
      _ => return None,
    },
    _ => return None,
  })
}
