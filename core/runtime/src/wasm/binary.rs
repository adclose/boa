//! What `wasmi` doesn't offer for a module: turning its start function into an export, and the
//! order of its imports and exports.
//!
//! An engine runs the start function while it creates an instance, where it can't be paused to
//! call JavaScript. As an export, it can be called afterwards like any other function.

/// The name of the export, which modules are unlikely to use themselves
pub(super) const START_EXPORT: &str = "\0boa:start";

const IMPORT_SECTION: u8 = 2;
const EXPORT_SECTION: u8 = 7;
const START_SECTION: u8 = 8;
const HEADER_LEN: usize = 8;

/// The kinds of imports and exports
pub(super) const FUNCTION: u8 = 0;
pub(super) const TABLE: u8 = 1;
pub(super) const MEMORY: u8 = 2;
pub(super) const GLOBAL: u8 = 3;

fn read_u32(bytes: &[u8], position: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    for shift in (0..35).step_by(7) {
        let byte = *bytes.get(*position)?;
        *position += 1;
        value |= u32::from(byte & 0x7f).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Skip an integer of any size.
fn skip_integer(bytes: &[u8], position: &mut usize) -> Option<()> {
    while bytes.get(*position)? & 0x80 != 0 {
        *position += 1;
    }
    *position += 1;
    Some(())
}

fn read_name<'a>(bytes: &'a [u8], position: &mut usize) -> Option<&'a str> {
    let len = read_u32(bytes, position)? as usize;
    let end = position.checked_add(len)?;
    let name = std::str::from_utf8(bytes.get(*position..end)?).ok()?;
    *position = end;
    Some(name)
}

fn write_integer(out: &mut Vec<u8>, mut value: usize) {
    loop {
        let byte = value.to_le_bytes()[0] & 0x7f;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// The sections of a module, or `None` if it isn't valid
fn sections(wasm: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut sections = Vec::new();
    let mut position = HEADER_LEN;
    while position < wasm.len() {
        let id = wasm[position];
        position += 1;
        let len = read_u32(wasm, &mut position)? as usize;
        let end = position.checked_add(len)?;
        sections.push((id, wasm.get(position..end)?));
        position = end;
    }
    Some(sections)
}

/// Which kinds of items a module imports, in the order that they have there, or `None` if this
/// can't be determined
pub(super) fn import_kinds(wasm: &[u8]) -> Option<Vec<u8>> {
    let sections = sections(wasm)?;
    let Some((_, content)) = sections.iter().find(|(id, _)| *id == IMPORT_SECTION) else {
        return Some(Vec::new());
    };
    let mut position = 0;
    let count = read_u32(content, &mut position)?;
    (0..count)
        .map(|_| {
            read_name(content, &mut position)?;
            read_name(content, &mut position)?;
            let kind = *content.get(position)?;
            position += 1;
            match kind {
                FUNCTION => skip_integer(content, &mut position)?,
                TABLE | MEMORY => {
                    if kind == TABLE {
                        // The type of the elements
                        position += 1;
                    }
                    let flags = *content.get(position)?;
                    position += 1;
                    skip_integer(content, &mut position)?;
                    if flags & 1 != 0 {
                        skip_integer(content, &mut position)?;
                    }
                }
                // The type and whether it's mutable
                GLOBAL => position += 2,
                _ => return None,
            }
            Some(kind)
        })
        .collect()
}

/// The names and indices of the exports of a module, in the order that they have there, or
/// `None` if it isn't valid
pub(super) fn exports(wasm: &[u8]) -> Option<Vec<(String, u32)>> {
    let sections = sections(wasm)?;
    let Some((_, content)) = sections.iter().find(|(id, _)| *id == EXPORT_SECTION) else {
        return Some(Vec::new());
    };
    let mut position = 0;
    let count = read_u32(content, &mut position)?;
    (0..count)
        .map(|_| {
            let name = read_name(content, &mut position)?;
            // What kind of item this is
            position += 1;
            Some((name.to_string(), read_u32(content, &mut position)?))
        })
        .collect()
}

/// The module with its start function as an export, or `None` if it has no start function.
/// Modules that aren't valid may give anything, so they have to be validated before.
pub(super) fn export_start_function(wasm: &[u8]) -> Option<Vec<u8>> {
    let mut sections = sections(wasm)?;
    let start = sections.iter().position(|(id, _)| *id == START_SECTION)?;
    let start = read_u32(sections.remove(start).1, &mut 0)?;

    let mut entry = Vec::new();
    write_integer(&mut entry, START_EXPORT.len());
    entry.extend_from_slice(START_EXPORT.as_bytes());
    entry.push(FUNCTION);
    write_integer(&mut entry, start as usize);

    let mut out = Vec::with_capacity(wasm.len() + 32);
    out.extend_from_slice(wasm.get(..HEADER_LEN)?);
    let mut is_added = false;
    let add_exports = |out: &mut Vec<u8>, count: u32, entries: &[u8]| {
        let mut content = Vec::new();
        write_integer(&mut content, count as usize + 1);
        content.extend_from_slice(entries);
        content.extend_from_slice(&entry);
        out.push(EXPORT_SECTION);
        write_integer(out, content.len());
        out.extend_from_slice(&content);
    };
    for (id, content) in sections {
        if id == EXPORT_SECTION {
            let mut entries = 0;
            let count = read_u32(content, &mut entries)?;
            add_exports(&mut out, count, &content[entries..]);
            is_added = true;
            continue;
        }
        // The sections after the exports: elements, code, data and the data count
        if !is_added && id > EXPORT_SECTION {
            add_exports(&mut out, 0, &[]);
            is_added = true;
        }
        out.push(id);
        write_integer(&mut out, content.len());
        out.extend_from_slice(content);
    }
    is_added.then_some(out)
}
