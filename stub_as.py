#!/usr/bin/env python3
"""Create a minimal x86-64 PE executable that acts as a stub `as.exe`.

dlltool spawns `as.exe` to assemble import-library definition files.
This stub accepts any arguments, writes a minimal valid COFF object file
to the output (if -o is given), and exits 0. Good enough for dlltool's
needs when generating import libraries for Windows system DLLs.
"""

import struct
import sys
import os


def write_coff_object(path):
    """Write a minimal valid COFF object file with one empty section."""
    MACHINE_AMD64 = 0x8664
    SECT_CHAR_CODE = 0x60000020  # CNT_CODE | MEM_EXECUTE | MEM_READ

    # COFF header: 20 bytes
    # Machine(2) NumberOfSections(2) TimeDateStamp(4) PointerToSymbolTable(4)
    # NumberOfSymbols(4) SizeOfOptionalHeader(2) Characteristics(2)
    header = struct.pack("<HHIIIHH",
        MACHINE_AMD64,   # Machine
        1,               # NumberOfSections (.text only)
        0,               # TimeDateStamp
        60,              # PointerToSymbolTable (after section header)
        4,               # NumberOfSymbols (file + aux + section + aux)
        0,               # SizeOfOptionalHeader
        0,               # Characteristics
    )

    # Section header: 40 bytes
    # Name(8) VirtualSize(4) VirtualAddress(4) SizeOfRawData(4)
    # PointerToRawData(4) PointerToRelocations(4) PointerToLinenumbers(4)
    # NumberOfRelocations(2) NumberOfLinenumbers(2) Characteristics(4)
    section = struct.pack("<8sIIIIIHHI",
        b".text\0\0\0",   # Name
        0,               # VirtualSize
        0,               # VirtualAddress
        0,               # SizeOfRawData
        0,               # PointerToRawData
        0,               # PointerToRelocations
        0,               # PointerToLinenumbers
        0,               # NumberOfRelocations
        0,               # NumberOfLinenumbers
        SECT_CHAR_CODE,  # Characteristics
    )

    # Symbol table entries (18 bytes each)
    SYM_CLASS_FILE = 0x67
    SYM_CLASS_STATIC = 0x03
    SECTION_UNDEF = 0

    def symbol_entry(name, value, section_num, sym_type, storage_class, num_aux):
        name_field = name.ljust(8, b"\0")
        return struct.pack("<8sIHHBB",
            name_field, value, section_num, sym_type, storage_class, num_aux)

    def aux_section_symbol():
        # Auxiliary symbol for section definition: 18 bytes
        return struct.pack("<IHH4sHBBxx",
            0,   # Size of section
            0,   # Number of relocations
            0,   # Number of line numbers
            b"\0\0\0\0",  # Checksum
            0,   # Number
            0,   # Selection
            0,   # Padding
        )

    symtab = b""
    # File symbol + aux (filename)
    symtab += symbol_entry(b".file\0\0\0", 0, SECTION_UNDEF, 0, SYM_CLASS_FILE, 1)
    symtab += b"as.exe\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"  # 18 bytes filename
    # Section symbol (.text, index=1) + aux
    symtab += symbol_entry(b".text\0\0\0", 0, 1, 0, SYM_CLASS_STATIC, 1)
    symtab += aux_section_symbol()

    # String table: just size field (4 bytes)
    string_table = struct.pack("<I", 4)

    with open(path, "wb") as f:
        f.write(header + section + symtab + string_table)


def main():
    args = sys.argv[1:]
    output = None
    i = 0
    while i < len(args):
        if args[i] == "-o" and i + 1 < len(args):
            output = args[i + 1]
            i += 2
        elif args[i].startswith("-o"):
            output = args[i][2:]
            i += 1
        else:
            i += 1

    if output:
        # Write a minimal COFF object so dlltool can process it
        write_coff_object(output)
    else:
        # No output specified, just create nothing meaningful
        pass

    sys.exit(0)


if __name__ == "__main__":
    main()
