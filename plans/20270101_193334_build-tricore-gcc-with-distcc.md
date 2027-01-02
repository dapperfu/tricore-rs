# Build the TriCore GCC toolchain from source with distcc

## Goal

Build `/projects/llvm-tricore/reference/tricore-gcc-toolchain-13.4.1` from source and install it into `compiler/gcc`, which git ignores. distcc spreads the compiling over its hosts, with as many jobs as `distcc -j` says.

## Findings

- The files of the reference tree are those of the upstream tag `13.4.1`, but its three submodules are empty. The tag names their commits: `tricore-gcc` 59834f272d9c, `tricore-binutils-gdb` 78ccc076bc8c, `tricore-newlib-cygwin` 240a8f676ea9.
- Plain `gcc` is 13.3 on 10.0.0.20 and 15.2 on the other hosts. `gcc-15` and `g++-15` are 15.2.0 on all of them.
- GCC 15 reads C as C23 by default, which the old GMP and binutils sources do not support.
- The remote hosts have no `tricore-elf-gcc`, so newlib, libgcc and libstdc++ compile on this machine only.

## Design

- The reference tree stays as it is. The sources and the objects go to `compiler/build`, and `configure` gets the sources with its `--with-*-src` options.
- The compilers are `distcc gcc-15 -std=gnu17` and `distcc g++-15`.
- The target is `stamps/build-gcc-stage2`, the one that `docs/building.md` of the toolchain names.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | Where do the missing sources come from? | The repositories in `.gitmodules`, at the commits of tag 13.4.1 |
| 2 | May the build write into the reference tree? | No |
| 3 | Is all of `compiler` ignored? | Only `compiler/gcc` and `compiler/build` |
| 4 | How many jobs? | The number `distcc -j` prints |
| 5 | Which host compiler? | GCC 15.2, the same version on every host |
| 6 | Is QEMU built too? | No. This project is a simulator itself, and the request is for GCC |
| 7 | Is GDB built too? | No, the documented target does not include it |
| 8 | Debug symbols in the tools themselves? | No, they only make the tools larger |
| 9 | Are the C++ library and all multilibs built? | Yes, as the toolchain does by default |
| 10 | Does `TRICORE_GCC` of the Makefiles point to it by default? | No, the default stays. The path is passed as before |
| 11 | Are the build files kept? | Yes, for a later rebuild. They are ignored by git |

## Result

The toolchain of tag 13.4.1 needs two fixes of its source. They are in the fetched copies only, and `compiler/build` is not in git, so they are here too.

1. binutils, `bfd/elf32-mcs.c`: `mcs_info_to_howto_rela` returned nothing, but its caller checks the result. GCC 15 rejects this.

```diff
diff --git a/bfd/elf32-mcs.c b/bfd/elf32-mcs.c
index 91a5988c..be406961 100644
--- a/bfd/elf32-mcs.c
+++ b/bfd/elf32-mcs.c
@@ -234,7 +234,7 @@ mcs_reloc_name_lookup (bfd *abfd ATTRIBUTE_UNUSED,
 
 /* Set the howto pointer for an Lattice Mico32 ELF reloc.  */
 
-static void
+static bool
 mcs_info_to_howto_rela (bfd *abfd ATTRIBUTE_UNUSED,
                          arelent *cache_ptr,
                          Elf_Internal_Rela *dst)
@@ -244,6 +244,7 @@ mcs_info_to_howto_rela (bfd *abfd ATTRIBUTE_UNUSED,
   r_type = ELF32_R_TYPE (dst->r_info);
   BFD_ASSERT (r_type < (unsigned int) R_MCS_max);
   cache_ptr->howto = &mcs_elf_howto_table[r_type];
+  return true;
 }
 
 /* Handle the R_PPC_ADDR16_HA and R_PPC_REL16_HA relocs.  */
```

2. GCC, `tricore.cc`: with `-fdata-sections` a variable came into `.led1` and not `.data.led1`. No rule of a linker script matches that, so the startup code did not initialize it. This is issue 22 of `NoMore201/tricore-gcc-toolchain`.

```diff
diff --git a/gcc/config/tricore/tricore.cc b/gcc/config/tricore/tricore.cc
index 82065e535..74b5a9df6 100644
--- a/gcc/config/tricore/tricore.cc
+++ b/gcc/config/tricore/tricore.cc
@@ -9479,7 +9479,7 @@ tric_asm_unique_section (tree decl, int reloc)
           else                      ss3 = SS_ALIGN_1;
         }
 
-	  tsec = (const tric_section_t*) tric_data_section[ss1][ss2][ss3]->unnamed.data;
+	  tsec = tric_data_section_ext[ss1][ss2][ss3];
     }
   name = IDENTIFIER_POINTER (DECL_ASSEMBLER_NAME (decl));
   name = targetm.strip_name_encoding (name);
```

- `MAKEINFO=true` leaves out the info manuals, because `makeinfo` is not installed.
- 79 of the 80 checks of `make -C examples test` pass. `Stack_Monitor_TC334` expects the exact stack sizes of GCC 11.3.1, and GCC 13.4.1 uses 8 bytes more.

## TODO

- [x] Save and commit this plan
- [x] Ignore `compiler/gcc` and `compiler/build` in git
- [x] Build and install with distcc
- [x] Check the compiler: versions, C and C++ programs, an example of this project in the simulator
