---
system: gba
component: "e-Reader card file variants and recognition"
question: "Which BMP encodings and strip framings occur in the owner's set, which producers treat the global Data Header checksum as advisory, and when does reduced BIN need a nondefault Primary Type?"
impact: unrated
filed_from: "e-Reader spec (#475)"
---
# U-2669 — e-Reader card file variants and recognition

**Question.** Which BMP encodings and strip framings occur in the owner's set, which producers treat the global Data Header checksum as advisory, and when does reduced BIN need a nondefault Primary Type?

**Why it matters.** Some imports can have a recognizable size but still lose framing, choose the wrong card type or reject valid inputs. Full BIN and RAW can carry several strips.

**What the references say.** GBATEK documents 1-bpp BMP, concatenated RAW/full BIN and a one-strip legacy BIN with insufficient type metadata. CaitSith2 documents the reduced fields and typical card types. mGBA accepts several single-strip lengths and separate packed bitmap buffers. Five RAW strips in the local owner mirror match the repeated-header layout and the three checksums. The inspected archives contained no BIN or BMP members.

**How it could be settled.** Inspect representative owner BIN and BMP files individually by hash and compare their normalized output with a separate tool and a guest reader. Record palette, orientation, dimensions, layout and header flags rather than distributing card data.

**Current implementation choice.** Recognize structured RAW and BIN and the uncompressed 1-bpp BMP variants in the module header. Diagnose a global checksum mismatch independently. Report unsupported or ambiguous geometry and allow explicit legacy type metadata.
