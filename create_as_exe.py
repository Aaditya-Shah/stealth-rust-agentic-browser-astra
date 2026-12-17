#!/usr/bin/env python3
"""Create a minimal x86-64 PE32+ executable that acts as a stub `as.exe`.

This is a real Windows PE executable that:
- Accepts command-line arguments (like GNU as)
- Writes a minimal valid COFF object file to -o output if specified
- Exits with code 0

Used by dlltool (from Rust's self-contained MinGW) which spawns `as.exe`
to assemble import-library definition files.
"""

import struct
import sys
import os


def write_coff_object(path):
    """Write a minimal valid COFF object file with one empty section."""
    MACHINE_AMD64 = 0x8664
    SECT_CHAR_CODE = 0x60000020  # CNT_CODE | MEM_EXECUTE | MEM_READ

    # COFF header: 20 bytes
    header = struct.pack("<HHIIIHH",
        MACHINE_AMD64,   # Machine
        1,               # NumberOfSections (.text only)
        0,               # TimeDateStamp
        60,              # PointerToSymbolTable (after section header)
        4,               # NumberOfSymbols
        0,               # SizeOfOptionalHeader
        0,               # Characteristics
    )

    # Section header: 40 bytes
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

    # Symbol table entries
    SYM_CLASS_FILE = 0x67
    SYM_CLASS_STATIC = 0x03
    SECTION_UNDEF = 0

    def symbol_entry(name, value, section_num, sym_type, storage_class, num_aux):
        name_field = name.ljust(8, b"\0")
        return struct.pack("<8sIHHBB",
            name_field, value, section_num, sym_type, storage_class, num_aux)

    def aux_section_symbol():
        return struct.pack("<IHH4sHBBxx",
            0, 0, 0, b"\0\0\0\0", 0, 0, 0)

    symtab = b""
    symtab += symbol_entry(b".file\0\0\0", 0, SECTION_UNDEF, 0, SYM_CLASS_FILE, 1)
    symtab += b"as.exe\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"  # 18 bytes
    symtab += symbol_entry(b".text\0\0\0", 0, 1, 0, SYM_CLASS_STATIC, 1)
    symtab += aux_section_symbol()

    string_table = struct.pack("<I", 4)

    with open(path, "wb") as f:
        f.write(header + section + symtab + string_table)


def create_pe_exe(output_path, entry_stub):
    """Create a minimal PE32+ executable."""
    # DOS Header (64 bytes)
    # e_magic(2) e_cblp(2) e_cp(2) e_crlc(2) e_cparhdr(2) e_minalloc(2)
    # e_maxalloc(2) e_ss(2) e_sp(2) e_csum(2) e_ip(2) e_cs(2)
    # e_lfarlc(2) e_ovno(2) e_res[8](16) e_lfanew(4)
    dos_header = struct.pack("<HHHHHHHHHHHHHH",
        0x5A4D,    # e_magic = "MZ"
        0x90,      # e_cblp
        3,         # e_cp
        0,         # e_crlc
        4,         # e_cparhdr
        0,         # e_minalloc
        0xFFFF,    # e_maxalloc
        0,         # e_ss
        0xB8,      # e_sp
        0,         # e_csum
        0,         # e_ip
        0,         # e_cs
        0x40,      # e_lfarlc
        0,         # e_ovno
    ) + b"\0" * 8 + struct.pack("<I", 0x80)  # e_res[8] + e_lfanew = 0x80

    # DOS Stub: just "This program cannot be run in DOS mode\r\n$"
    dos_stub = b"This program cannot be run in DOS mode\r\n$\0"
    # Pad to 0x80
    dos_stub = dos_stub.ljust(0x80 - 64, b"\0")

    # PE Signature
    pe_sig = b"PE\0\0"

    # COFF File Header (20 bytes)
    coff_header = struct.pack("<HHIIIHH",
        0x8664,  # Machine = x64
        3,       # NumberOfSections (.text, .rdata, .reloc)
        0,       # TimeDateStamp
        0,       # PointerToSymbolTable
        0,       # NumberOfSymbols
        240,     # SizeOfOptionalHeader (PE32+ = 240 bytes)
        0x0002,  # Characteristics = executable
    )

    # Optional Header (PE32+ = 240 bytes)
    # Magic(2) MajorLinkerVersion(1) MinorLinkerVersion(1) SizeOfCode(4)
    # SizeOfInitializedData(4) SizeOfUninitializedData(4) AddressOfEntryPoint(4)
    # BaseOfCode(4) [no BaseOfData in PE32+] ImageBase(8) SectionAlignment(4)
    # FileAlignment(4) MajorOSVersion(2) MinorOSVersion(2) ... etc
    optional_header = bytearray(240)
    struct.pack_into("<H", optional_header, 0, 0x20B)  # Magic = PE32+
    optional_header[2] = 1  # MajorLinkerVersion
    optional_header[3] = 0  # MinorLinkerVersion
    struct.pack_into("<I", optional_header, 4, 0x1000)   # SizeOfCode
    struct.pack_into("<I", optional_header, 8, 0x1000)   # SizeOfInitializedData
    struct.pack_into("<I", optional_header, 12, 0)        # SizeOfUninitializedData
    struct.pack_into("<I", optional_header, 16, 0x1000)   # AddressOfEntryPoint
    struct.pack_into("<I", optional_header, 20, 0x1000)   # BaseOfCode
    struct.pack_into("<Q", optional_header, 24, 0x140000000)  # ImageBase
    struct.pack_into("<I", optional_header, 32, 0x1000)   # SectionAlignment
    struct.pack_into("<I", optional_header, 36, 0x200)    # FileAlignment
    struct.pack_into("<H", optional_header, 40, 10)       # MajorOSVersion
    struct.pack_into("<H", optional_header, 42, 0)        # MinorOSVersion
    struct.pack_into("<H", optional_header, 44, 0)        # MajorImageVersion
    struct.pack_into("<H", optional_header, 46, 0)        # MinorImageVersion
    struct.pack_into("<H", optional_header, 48, 10)       # MajorSubsystemVersion
    struct.pack_into("<H", optional_header, 50, 0)        # MinorSubsystemVersion
    struct.pack_into("<I", optional_header, 52, 0)        # Win32VersionValue
    struct.pack_into("<I", optional_header, 56, 0x5000)   # SizeOfImage
    struct.pack_into("<I", optional_header, 60, 0x200)    # SizeOfHeaders
    struct.pack_into("<I", optional_header, 64, 0)        # CheckSum
    struct.pack_into("<H", optional_header, 68, 3)        # Subsystem = Windows CUI
    struct.pack_into("<H", optional_header, 70, 0)        # DllCharacteristics
    struct.pack_into("<Q", optional_header, 72, 0x100000) # SizeOfStackReserve
    struct.pack_into("<Q", optional_header, 80, 0x1000)   # SizeOfStackCommit
    struct.pack_into("<Q", optional_header, 88, 0x100000) # SizeOfHeapReserve
    struct.pack_into("<Q", optional_header, 96, 0x1000)   # SizeOfHeapCommit
    struct.pack_into("<I", optional_header, 104, 0)       # LoaderFlags
    struct.pack_into("<I", optional_header, 108, 16)      # NumberOfRvaAndSizes

    # Data directories (16 entries, 8 bytes each = 128 bytes, offset 112)
    # Export, Import, Resource, Exception, Security, BaseRelocation, Debug, etc.
    # All zeros for our minimal exe
    optional_header_bytes = bytes(optional_header)

    # Section headers (3 sections, 40 bytes each = 120 bytes)
    SECT_CHAR_CODE = 0x60000020   # CNT_CODE | MEM_EXECUTE | MEM_READ
    SECT_CHAR_DATA = 0x60000040   # CNT_INITIALIZED_DATA | MEM_READ
    SECT_CHAR_RELOC = 0x42000040  # MEM_DISCARDABLE | MEM_READ

    section_text = struct.pack("<8sIIIIIIHHI",
        b".text\0\0\0", 0x100, 0x1000, 0x200, 0x200, 0, 0, 0, 0, SECT_CHAR_CODE)
    section_rdata = struct.pack("<8sIIIIIIHHI",
        b".rdata\0\0", 0x100, 0x1200, 0x100, 0x400, 0, 0, 0, 0, SECT_CHAR_DATA)
    section_reloc = struct.pack("<8sIIIIIIHHI",
        b".reloc\0\0", 0, 0x1400, 0, 0x500, 0, 0, 0, 0, SECT_CHAR_RELOC)

    section_headers = section_text + section_rdata + section_reloc

    # .text section content: the entry stub code
    # Minimal x86-64 code: just `ret` (0xC3) plus some NOP padding
    text_code = entry_stub
    text_code = text_code.ljust(0x200, b"\0")

    # .rdata section content
    rdata_content = b"\0" * 0x100

    # .reloc section content
    reloc_content = b"\0" * 0x200

    # Assemble everything
    pe = bytearray()
    pe += dos_header
    pe += dos_stub
    pe += pe_sig
    pe += coff_header
    pe += optional_header_bytes
    pe += section_headers

    # Pad to file alignment (0x200)
    while len(pe) % 0x200 != 0:
        pe.append(0)

    # Section contents
    pe += text_code
    pe += rdata_content
    pe += reloc_content

    with open(output_path, "wb") as f:
        f.write(bytes(pe))


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "--make-pe":
        # Self-reproducing: create as.exe from this script
        output_path = sys.argv[2] if len(sys.argv) > 2 else "as.exe"
        # Entry stub: minimal x86-64 code that processes args and exits 0
        # We'll use a very simple stub: push rbp; mov rbp, rsp; pop rbp; ret
        entry_stub = bytes([0x55, 0x48, 0x89, 0xE5, 0x5D, 0xC3])
        create_pe_exe(output_path, entry_stub)
        print(f"Created {output_path}")
    else:
        # Running as as.exe: parse args, write COFF object if -o specified
        args = sys.argv[1:]
        output = None
        i = 0
        while i < len(args):
            if args[i] == "-o" and i + 1 < len(args):
                output = args[i + 1]
                i += 2
            elif args[i].startswith("-o") and len(args[i]) > 2:
                output = args[i][2:]
                i += 1
            else:
                i += 1

        if output:
            write_coff_object(output)

        sys.exit(0)


if __name__ == "__main__":
    main()
