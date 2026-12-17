#!/usr/bin/env python3
"""Create minimal empty COFF object files for crtbegin.o and crtend.o.

These are stubs that ld will accept (valid COFF format) but that define
no symbols, so they won't conflict with crt2.o which provides the real
C runtime entry points. Pure Rust code doesn't need C++ constructors/destructors.
"""

import struct
import os

OUT_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "mingw-rt")

MACHINE_AMD64 = 0x8664
SECTION_TEXT = b".text\0\0\0"
SECT_CHAR_CODE = 0x60000020  # CNT_CODE | MEM_EXECUTE | MEM_READ
SYM_CLASS_FILE = 0x67
SYM_CLASS_STATIC = 0x03
SECTION_UNDEF = 0


def coff_header(num_symbols, ptr_to_symtab):
    return struct.pack("<HHIIIHH",
        MACHINE_AMD64,      # Machine (WORD)
        1,                  # NumberOfSections (WORD) - just .text
        0,                  # TimeDateStamp (DWORD)
        ptr_to_symtab,      # PointerToSymbolTable (DWORD)
        num_symbols,        # NumberOfSymbols (DWORD)
        0,                  # SizeOfOptionalHeader (WORD)
        0,                  # Characteristics (WORD)
    )


def section_header(name, vsize, vaddr, size_raw, ptr_raw, characteristics):
    return struct.pack("<8sIIIIIIHHI",
        name,               # Name (8 bytes)
        vsize,              # VirtualSize (DWORD)
        vaddr,              # VirtualAddress (DWORD)
        size_raw,           # SizeOfRawData (DWORD)
        ptr_raw,            # PointerToRawData (DWORD)
        0,                  # PointerToRelocations (DWORD)
        0,                  # PointerToLinenumbers (DWORD)
        0,                  # NumberOfRelocations (WORD)
        0,                  # NumberOfLinenumbers (WORD)
        characteristics,    # Characteristics (DWORD)
    )


def symbol_entry(name, value, section, sym_type, storage_class, num_aux):
    # COFF symbol table entry is 18 bytes:
    # Name: 8 bytes
    # Value: 4 bytes (DWORD)
    # SectionNumber: 2 bytes (WORD)
    # Type: 2 bytes (WORD)
    # StorageClass: 1 byte (BYTE)
    # NumberOfAuxSymbols: 1 byte (BYTE)
    # Total: 8+4+2+2+1+1 = 18 bytes
    name_field = name.ljust(8, b"\0")
    return struct.pack("<8sIHHBB",
        name_field,
        value,
        section,
        sym_type,
        storage_class,
        num_aux,
    )


def aux_section_symbol(length, num_relocs, num_linenums):
    # Auxiliary symbol for section definition: 18 bytes
    return struct.pack("<IHH4sHBBxx",
        length,             # Size of section (DWORD)
        num_relocs,         # Number of relocations (WORD)
        num_linenums,       # Number of line numbers (WORD)
        b"\0\0\0\0",        # Checksum (4 bytes)
        0,                  # Number (WORD)
        0,                  # Selection (BYTE)
        0,                  # Padding (BYTE)
    )


def build_object(obj_filename):
    """Build a minimal COFF object with one empty .text section, no defined symbols."""
    # Section .text: no data
    size_of_raw_data = 0
    ptr_to_raw_data = 0

    # Symbol table:
    # 0: File symbol (.file) + 1 aux (filename, 18 bytes)
    # 2: Section symbol (.text, section index=1) + 1 aux
    num_symbols = 4

    ptr_to_symtab = 20                    # COFF header size
    section_hdr_start = 20
    symtab_start = section_hdr_start + 40  # after section header

    # String table: just the size field (4 bytes), no strings
    string_table = struct.pack("<I", 4)

    buf = b""
    buf += coff_header(num_symbols, symtab_start)
    buf += section_header(SECTION_TEXT, 0, 0, size_of_raw_data, ptr_to_raw_data, SECT_CHAR_CODE)

    # Symbol table entries
    symtab = b""
    # 0: File symbol
    symtab += symbol_entry(b".file\0\0\0", 0, SECTION_UNDEF, 0, SYM_CLASS_FILE, 1)
    # Aux for file symbol: filename (18 bytes)
    symtab += obj_filename.ljust(18, b"\0")[:18]
    # 2: Section symbol for .text
    symtab += symbol_entry(b".text\0\0\0", 0, 1, 0, SYM_CLASS_STATIC, 1)
    # Aux for section symbol
    symtab += aux_section_symbol(0, 0, 0)

    buf += symtab
    buf += string_table

    return buf


def main():
    os.makedirs(OUT_DIR, exist_ok=True)

    for name in [b"crtbegin.o", b"crtend.o"]:
        data = build_object(name)
        path = os.path.join(OUT_DIR, name.decode("ascii"))
        with open(path, "wb") as f:
            f.write(data)
        fsize = os.path.getsize(path)
        print(f"Wrote {path} ({fsize} bytes)")


if __name__ == "__main__":
    main()
