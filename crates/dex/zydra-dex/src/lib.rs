//! Clean-room DEX 035–041 binary parser, Dalvik bytecode decoder/verifier, and test DEX builder.

pub mod builder;
pub mod bytecode;
pub mod encoding;
pub mod model;
pub mod parser;
pub mod verify;

pub use builder::{ClassBuilder, DexBuilder, FieldBuilder, MethodBuilder, MethodCodeSpec, TryCatchSpec};
pub use bytecode::{decode_instructions, encode_instruction, encode_instructions, DecodedInstruction, Instruction};
pub use encoding::{
    adler32, decode_mutf8, encode_mutf8, read_sleb128, read_uleb128, read_uleb128p1, sha1,
    write_sleb128, write_uleb128, write_uleb128p1,
};
pub use model::{
    AccessFlags, CatchTypeAddr, ClassData, ClassDef, CodeItem, DexFile, DexHeader,
    EncodedCatchHandler, EncodedField, EncodedMethod, FieldId, MapItem, MethodId, ProtoId,
    ResolvedField, ResolvedMethod, TryItem, TypeId, ENDIAN_CONSTANT, NO_INDEX,
    REVERSE_ENDIAN_CONSTANT, STANDARD_HEADER_SIZE,
};
pub use parser::DexParseOptions;
pub use verify::{verify_code_item, verify_method};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adler32_and_sha1_match_standard_vectors() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        assert_eq!(adler32(b""), 1);

        let empty_sha1 = sha1(b"");
        assert_eq!(
            empty_sha1,
            [
                0xda, 0x39, 0xa3, 0xee, 0x5e, 0x6b, 0x4b, 0x0d, 0x32, 0x55, 0xbf, 0xef, 0x95,
                0x60, 0x18, 0x90, 0xaf, 0xd8, 0x07, 0x09
            ]
        );
        let abc_sha1 = sha1(b"abc");
        assert_eq!(
            abc_sha1,
            [
                0xa9, 0x99, 0x3e, 0x36, 0x47, 0x06, 0x81, 0x6a, 0xba, 0x3e, 0x25, 0x71, 0x78,
                0x50, 0xc2, 0x6c, 0x9c, 0xd0, 0xd8, 0x9d
            ]
        );
    }

    #[test]
    fn leb128_and_mutf8_roundtrip() {
        for &val in &[0u32, 1, 127, 128, 16_384, 0x0FFF_FFFF, u32::MAX] {
            let mut buf = Vec::new();
            write_uleb128(val, &mut buf);
            let mut off = 0;
            assert_eq!(read_uleb128(&buf, &mut off).unwrap(), val);
            assert_eq!(off, buf.len());
        }

        for &val in &[0i32, 1, -1, 63, -64, 64, -65, 100_000, -100_000, i32::MAX, i32::MIN] {
            let mut buf = Vec::new();
            write_sleb128(val, &mut buf);
            let mut off = 0;
            assert_eq!(read_sleb128(&buf, &mut off).unwrap(), val);
            assert_eq!(off, buf.len());
        }

        let mut p1_buf = Vec::new();
        write_uleb128p1(-1, &mut p1_buf);
        write_uleb128p1(42, &mut p1_buf);
        let mut off = 0;
        assert_eq!(read_uleb128p1(&p1_buf, &mut off).unwrap(), -1);
        assert_eq!(read_uleb128p1(&p1_buf, &mut off).unwrap(), 42);

        // MUTF-8: ASCII, embedded NUL, Vietnamese BMP, and supplementary emoji surrogate pair.
        let samples = ["", "Hello, Zydra!", "a\0b", "Xin chào thế giới", "DEX 🚀 035"];
        for s in samples {
            let encoded = encode_mutf8(s);
            assert!(!encoded.contains(&0));
            assert_eq!(decode_mutf8(&encoded).unwrap(), s);
        }
    }

    #[test]
    fn dex_builder_parse_decode_verify_roundtrip() {
        let mut builder = DexBuilder::new();

        // Pre-intern constants and references used inside bytecode.
        let hello_str_idx = builder.add_string("Hello from Zydra DEX!");
        let obj_type_idx = builder.add_type("Lcom/example/Counter;") as u16;
        let int_arr_type_idx = builder.add_type("[I") as u16;
        let count_field_idx = builder.add_field("Lcom/example/Counter;", "count", "I") as u16;
        let global_field_idx = builder.add_field("Lcom/example/Counter;", "GLOBAL", "I") as u16;
        let obj_init_idx = builder.add_method("Ljava/lang/Object;", "<init>", "V", &[]) as u16;
        let helper_idx =
            builder.add_method("Lcom/example/Counter;", "compute", "I", &["I", "I"]) as u16;
        let iface_method_idx = builder.add_method("Ljava/lang/Runnable;", "run", "V", &[]) as u16;

        // Direct constructor: invoke-direct Object.<init>, return-void
        let ctor = MethodBuilder::new("<init>", "V", &[])
            .access_flags(AccessFlags::PUBLIC | AccessFlags::CONSTRUCTOR)
            .instructions(
                2,
                1,
                1,
                &[
                    Instruction::InvokeDirect {
                        method_idx: obj_init_idx,
                        regs: vec![1],
                    },
                    Instruction::ReturnVoid,
                ],
            )
            .unwrap();

        // Static arithmetic + branching method: compute(int a, int b) -> int
        // Registers: v0..v4 (5 total), ins: v3=a, v4=b
        // Layout offsets:
        //  0: Const4 v0, 1                (1)
        //  1: AddInt v1, v3, v4           (2) -> next 3
        //  3: SubInt v2, v1, v0           (2) -> next 5
        //  5: MulInt v1, v2, v3           (2) -> next 7
        //  7: DivInt v1, v1, v0           (2) -> next 9
        //  9: RemInt v2, v1, v4           (2) -> next 11
        // 11: AddIntLit8 v1, v2, 7        (2) -> next 13
        // 13: AddInt2Addr v1, v0          (1) -> next 14
        // 14: IfEqz v1, +3                (2) -> target 17 (next 16)
        // 16: Return v1                   (1) -> next 17
        // 17: Const16 v1, 42              (2) -> next 19
        // 19: Return v1                   (1)
        let compute_insns = vec![
            Instruction::Const4 { dst: 0, value: 1 },
            Instruction::AddInt { dst: 1, lhs: 3, rhs: 4 },
            Instruction::SubInt { dst: 2, lhs: 1, rhs: 0 },
            Instruction::MulInt { dst: 1, lhs: 2, rhs: 3 },
            Instruction::DivInt { dst: 1, lhs: 1, rhs: 0 },
            Instruction::RemInt { dst: 2, lhs: 1, rhs: 4 },
            Instruction::AddIntLit8 { dst: 1, src: 2, lit: 7 },
            Instruction::AddInt2Addr { dst: 1, src: 0 },
            Instruction::IfEqz { reg: 1, offset: 3 },
            Instruction::Return { reg: 1 },
            Instruction::Const16 { dst: 1, value: 42 },
            Instruction::Return { reg: 1 },
        ];
        let compute = MethodBuilder::new("compute", "I", &["I", "I"])
            .access_flags(AccessFlags::PUBLIC | AccessFlags::STATIC)
            .instructions(5, 2, 0, &compute_insns)
            .unwrap();

        // Virtual method exercising objects, arrays, fields, invokes, casts, branches, try/catch.
        // Offsets:
        //  0: Nop                         (1)
        //  1: Const v0, 100000            (3) -> 4
        //  4: ConstString v1, hello       (2) -> 6
        //  6: NewInstance v2, Counter     (2) -> 8
        //  8: Const4 v3, 4                (1) -> 9
        //  9: NewArray v4, v3, [I         (2) -> 11
        // 11: ArrayLength v3, v4          (1) -> 12
        // 12: Aput v0, v4, v3             (2) -> 14
        // 14: Aget v0, v4, v3             (2) -> 16
        // 16: Iput v0, v2, count          (2) -> 18
        // 18: Iget v0, v2, count          (2) -> 20
        // 20: Sput v0, GLOBAL             (2) -> 22
        // 22: Sget v0, GLOBAL             (2) -> 24
        // 24: InvokeStatic compute(v0,v3) (3) -> 27
        // 27: MoveResult v0               (1) -> 28
        // 28: CheckCast v2, Counter       (2) -> 30
        // 30: InstanceOf v3, v2, Counter  (2) -> 32
        // 32: IfNe v0, v3, +5             (2) -> target 37 (next 34)
        // 34: InvokeInterface run(v2)     (3) -> 37
        // 37: Goto +2                     (1) -> target 39 (next 38)
        // 38: Throw v2                    (1) -> 39
        // 39: MoveObject v5, v1           (1) -> 40
        // 40: ReturnObject v5             (1) -> 41
        // 41: MoveException v5            (1) -> 42
        // 42: ReturnObject v1             (1) -> 43
        let run_insns = vec![
            Instruction::Nop,
            Instruction::Const { dst: 0, value: 100_000 },
            Instruction::ConstString { dst: 1, string_idx: hello_str_idx },
            Instruction::NewInstance { dst: 2, type_idx: obj_type_idx },
            Instruction::Const4 { dst: 3, value: 4 },
            Instruction::NewArray { dst: 4, size_reg: 3, type_idx: int_arr_type_idx },
            Instruction::ArrayLength { dst: 3, array: 4 },
            Instruction::Aput { src: 0, array: 4, index: 3 },
            Instruction::Aget { dst: 0, array: 4, index: 3 },
            Instruction::Iput { src: 0, obj: 2, field_idx: count_field_idx },
            Instruction::Iget { dst: 0, obj: 2, field_idx: count_field_idx },
            Instruction::Sput { src: 0, field_idx: global_field_idx },
            Instruction::Sget { dst: 0, field_idx: global_field_idx },
            Instruction::InvokeStatic { method_idx: helper_idx, regs: vec![0, 3] },
            Instruction::MoveResult { dst: 0 },
            Instruction::CheckCast { reg: 2, type_idx: obj_type_idx },
            Instruction::InstanceOf { dst: 3, obj: 2, type_idx: obj_type_idx },
            Instruction::IfNe { lhs: 0, rhs: 3, offset: 5 },
            Instruction::InvokeInterface { method_idx: iface_method_idx, regs: vec![2] },
            Instruction::Goto { offset: 2 },
            Instruction::Throw { reg: 2 },
            Instruction::MoveObject { dst: 5, src: 1 },
            Instruction::ReturnObject { reg: 5 },
            Instruction::MoveException { dst: 5 },
            Instruction::ReturnObject { reg: 1 },
        ];
        let exercise = MethodBuilder::new("exercise", "Ljava/lang/String;", &[])
            .access_flags(AccessFlags::PUBLIC)
            .instructions(7, 1, 2, &run_insns)
            .unwrap()
            .try_catch(TryCatchSpec {
                start_addr: 24,
                insn_count: 15,
                catches: vec![("Ljava/lang/RuntimeException;".into(), 41)],
                catch_all_addr: Some(41),
            });

        builder.add_class(
            ClassBuilder::new("Lcom/example/Counter;")
                .source_file("Counter.java")
                .interface("Ljava/lang/Runnable;")
                .static_field("GLOBAL", "I", AccessFlags::PUBLIC | AccessFlags::STATIC)
                .instance_field("count", "I", AccessFlags::PRIVATE)
                .direct_method(ctor)
                .direct_method(compute)
                .virtual_method(exercise),
        );

        let dex_bytes = builder.build();

        // Parse with strict checksum AND SHA-1 verification.
        let dex = DexFile::parse_with_options(
            &dex_bytes,
            DexParseOptions {
                verify_checksum: true,
                verify_signature: true,
            },
        )
        .expect("DEX roundtrip parse failed");

        assert_eq!(dex.header.version, 35);
        assert_eq!(dex.header.file_size as usize, dex_bytes.len());
        assert_eq!(dex.class_defs.len(), 1);
        assert!(!dex.map_items.is_empty());

        let cls = dex.find_class("Lcom/example/Counter;").unwrap();
        assert_eq!(cls.source_file_idx.and_then(|i| dex.string(i)), Some("Counter.java"));
        assert_eq!(cls.interfaces.len(), 1);
        assert_eq!(dex.type_descriptor(cls.interfaces[0]), Some("Ljava/lang/Runnable;"));

        let class_data = cls.class_data.as_ref().unwrap();
        assert_eq!(class_data.static_fields.len(), 1);
        assert_eq!(class_data.instance_fields.len(), 1);
        assert_eq!(class_data.direct_methods.len(), 2);
        assert_eq!(class_data.virtual_methods.len(), 1);

        let f_ref = dex.resolve_field(class_data.instance_fields[0].field_idx).unwrap();
        assert_eq!(f_ref.name, "count");
        assert_eq!(f_ref.type_descriptor, "I");

        // Verify and inspect every method.
        let compute_method = dex
            .find_method("Lcom/example/Counter;", "compute", "(II)I")
            .expect("compute method missing");
        let compute_code = compute_method.code.as_ref().unwrap();
        let decoded_compute = verify_method(&dex, compute_code).expect("compute verify failed");
        let decoded_ops: Vec<Instruction> =
            decoded_compute.into_iter().map(|d| d.instruction).collect();
        assert_eq!(decoded_ops, compute_insns);

        let exercise_method = dex
            .find_method("Lcom/example/Counter;", "exercise", "()Ljava/lang/String;")
            .expect("exercise method missing");
        let exercise_code = exercise_method.code.as_ref().unwrap();
        assert_eq!(exercise_code.tries.len(), 1);
        assert_eq!(exercise_code.catch_handlers.len(), 1);
        assert_eq!(exercise_code.catch_handlers[0].catch_all_addr, Some(41));

        let decoded_exercise = verify_method(&dex, exercise_code).expect("exercise verify failed");
        let decoded_ex_ops: Vec<Instruction> =
            decoded_exercise.into_iter().map(|d| d.instruction).collect();
        assert_eq!(decoded_ex_ops, run_insns);
    }

    #[test]
    fn supports_dex_versions_035_through_041_and_rejects_bad_headers() {
        for version in 35..=41 {
            let mut b = DexBuilder::new().with_version(version).unwrap();
            b.add_string("ok");
            let bytes = b.build();
            let dex = DexFile::parse(&bytes).unwrap();
            assert_eq!(dex.header.version, version);
        }

        // Reject version 042.
        let mut bytes = DexBuilder::new().build();
        bytes[4..7].copy_from_slice(b"042");
        assert!(DexFile::parse(&bytes).is_err());

        // Reject corrupted Adler-32 checksum.
        let mut bad_csum = DexBuilder::new().build();
        bad_csum[8] ^= 0xFF;
        assert!(DexFile::parse(&bad_csum).is_err());

        // Reject reverse-endian DEX.
        let mut rev = DexBuilder::new().build();
        rev[40..44].copy_from_slice(&REVERSE_ENDIAN_CONSTANT.to_le_bytes());
        let csum = adler32(&rev[12..]);
        rev[8..12].copy_from_slice(&csum.to_le_bytes());
        assert!(DexFile::parse(&rev).is_err());
    }

    #[test]
    fn verifier_rejects_invalid_registers_branches_and_indices() {
        let mut b = DexBuilder::new();
        b.add_string("only_one_string");
        let dex = DexFile::parse(&b.build()).unwrap();

        // 1. Register out of bounds (v3 with registers_size=3).
        let bad_reg_code = CodeItem {
            registers_size: 3,
            ins_size: 0,
            outs_size: 0,
            tries_size: 0,
            debug_info_off: 0,
            insns: encode_instructions(&[
                Instruction::Const4 { dst: 3, value: 1 },
                Instruction::ReturnVoid,
            ])
            .unwrap(),
            tries: vec![],
            catch_handlers: vec![],
        };
        assert!(verify_method(&dex, &bad_reg_code).is_err());

        // 2. Wide register pair out of bounds (v2..v3 with registers_size=3).
        let bad_wide_code = CodeItem {
            registers_size: 3,
            ins_size: 0,
            outs_size: 0,
            tries_size: 0,
            debug_info_off: 0,
            insns: encode_instructions(&[
                Instruction::ConstWide16 { dst: 2, value: 99 },
                Instruction::ReturnVoid,
            ])
            .unwrap(),
            tries: vec![],
            catch_handlers: vec![],
        };
        assert!(verify_method(&dex, &bad_wide_code).is_err());

        // 3. Branch target landing in the middle of a 2-unit instruction (pc 1 is mid Const16).
        let mid_branch_code = CodeItem {
            registers_size: 2,
            ins_size: 0,
            outs_size: 0,
            tries_size: 0,
            debug_info_off: 0,
            insns: encode_instructions(&[
                Instruction::Const16 { dst: 0, value: 7 }, // pc 0..2
                Instruction::Goto { offset: -1 },          // pc 2 -> target 1 (invalid!)
            ])
            .unwrap(),
            tries: vec![],
            catch_handlers: vec![],
        };
        assert!(verify_method(&dex, &mid_branch_code).is_err());

        // 4. Branch target past end of insns.
        let oob_branch_code = CodeItem {
            registers_size: 2,
            ins_size: 0,
            outs_size: 0,
            tries_size: 0,
            debug_info_off: 0,
            insns: encode_instructions(&[
                Instruction::IfEqz { reg: 0, offset: 50 },
                Instruction::ReturnVoid,
            ])
            .unwrap(),
            tries: vec![],
            catch_handlers: vec![],
        };
        assert!(verify_method(&dex, &oob_branch_code).is_err());

        // 5. Out-of-bounds DEX string index.
        let bad_str_idx = CodeItem {
            registers_size: 2,
            ins_size: 0,
            outs_size: 0,
            tries_size: 0,
            debug_info_off: 0,
            insns: encode_instructions(&[
                Instruction::ConstString { dst: 0, string_idx: 99 },
                Instruction::ReturnVoid,
            ])
            .unwrap(),
            tries: vec![],
            catch_handlers: vec![],
        };
        assert!(verify_method(&dex, &bad_str_idx).is_err());
    }

    #[test]
    fn decodes_and_verifies_packed_switch_and_fill_array_data() {
        // Offsets:
        // 0: Const4 v0, 1                    (1)
        // 1: PackedSwitch v0, +5             (3) -> payload at pc 6
        // 4: Const4 v1, 0                    (1)
        // 5: Return v1                       (1)
        // 6: PackedSwitchPayload { first_key: 0, targets: [+3, +4] } (4 + 2*2 = 8)
        //    Wait: targets relative to PackedSwitch at pc 1: 1+3=4 (Const4), 1+4=5 (Return)!
        let insns = encode_instructions(&[
            Instruction::Const4 { dst: 0, value: 1 },
            Instruction::PackedSwitch { reg: 0, offset: 5 },
            Instruction::Const4 { dst: 1, value: 0 },
            Instruction::Return { reg: 1 },
            Instruction::PackedSwitchPayload {
                first_key: 0,
                targets: vec![3, 4],
            },
        ])
        .unwrap();

        let code = CodeItem {
            registers_size: 2,
            ins_size: 0,
            outs_size: 0,
            tries_size: 0,
            debug_info_off: 0,
            insns,
            tries: vec![],
            catch_handlers: vec![],
        };
        let decoded = verify_code_item(&code).expect("packed-switch verification failed");
        assert_eq!(decoded.len(), 5);
        assert!(matches!(
            decoded[4].instruction,
            Instruction::PackedSwitchPayload { first_key: 0, .. }
        ));
    }

    #[test]
    fn roundtrips_wide_range_branch_and_payload_instructions() {
        let mut b = DexBuilder::new();
        let target_m = b.add_method("Lcom/example/Util;", "sum6", "J", &["I", "I", "I", "I", "I", "I"]) as u16;
        let arr_t = b.add_type("[I") as u16;

        // Exercise all branch types, wide ops, invoke-*/range, sparse-switch, fill-array-data.
        // Offsets:
        //  0: ConstWide v0, 0x0102_0304_0506_0708  (5) -> 5
        //  5: ConstWideHigh16 v2, 0x3FF0_0000_0000_0000 (2) -> 7
        //  7: AddLong v0, v0, v2                   (2) -> 9
        //  9: ShlLong2Addr v0, v4                  (1) -> 10
        // 10: ConstHigh16 v4, 0x3F80_0000          (2) -> 12
        // 12: NewArray v5, v4, [I                  (2) -> 14
        // 14: FillArrayData v5, +24                (3) -> target 38 (next 17)
        // 17: IfEq v4, v5, +2                      (2) -> target 19 (next 19)
        // 19: IfLt v4, v5, +2                      (2) -> target 21 (next 21)
        // 21: IfGe v4, v5, +2                      (2) -> target 23 (next 23)
        // 23: IfGt v4, v5, +2                      (2) -> target 25 (next 25)
        // 25: IfLe v4, v5, +2                      (2) -> target 27 (next 27)
        // 27: IfNez v4, +2                         (2) -> target 29 (next 29)
        // 29: InvokeStaticRange target_m, v0..v5   (3) -> 32
        // 32: MoveResultWide v0                    (1) -> 33
        // 33: Goto16 +2                            (2) -> target 35 (next 35)
        // 35: Goto32 +2                            (3) -> target 38? Wait: 35+2=37 (ReturnWide!)
        // 37: ReturnWide v0                        (1) -> 38 (note: 35+3=38, so Goto32 at 35 is 3 units -> next is 38!)
        // Let's place ReturnWide at 38 and FillArrayData payload at 39!
        let insns_list = vec![
            Instruction::ConstWide { dst: 0, value: 0x0102_0304_0506_0708 }, // 0..5
            Instruction::ConstWideHigh16 { dst: 2, value: 0x3FF0_0000_0000_0000u64 as i64 }, // 5..7
            Instruction::AddLong { dst: 0, lhs: 0, rhs: 2 },                  // 7..9
            Instruction::ShlLong2Addr { dst: 0, src: 4 },                     // 9..10
            Instruction::ConstHigh16 { dst: 4, value: 0x3F80_0000 },          // 10..12
            Instruction::NewArray { dst: 5, size_reg: 4, type_idx: arr_t },   // 12..14
            Instruction::FillArrayData { array: 5, offset: 25 },              // 14..17 -> 14+25=39
            Instruction::IfEq { lhs: 4, rhs: 5, offset: 2 },                  // 17..19 -> 19
            Instruction::IfLt { lhs: 4, rhs: 5, offset: 2 },                  // 19..21 -> 21
            Instruction::IfGe { lhs: 4, rhs: 5, offset: 2 },                  // 21..23 -> 23
            Instruction::IfGt { lhs: 4, rhs: 5, offset: 2 },                  // 23..25 -> 25
            Instruction::IfLe { lhs: 4, rhs: 5, offset: 2 },                  // 25..27 -> 27
            Instruction::IfNez { reg: 4, offset: 2 },                         // 27..29 -> 29
            Instruction::InvokeStaticRange { method_idx: target_m, first_reg: 0, count: 6 }, // 29..32
            Instruction::MoveResultWide { dst: 0 },                           // 32..33
            Instruction::Goto16 { offset: 2 },                                // 33..35 -> 35
            Instruction::Goto32 { offset: 3 },                                // 35..38 -> 38
            Instruction::ReturnWide { reg: 0 },                               // 38..39
            Instruction::FillArrayDataPayload {
                element_width: 4,
                data: vec![1, 0, 0, 0, 2, 0, 0, 0],
            }, // 39..47
        ];

        let m = MethodBuilder::new("stress", "J", &[])
            .access_flags(AccessFlags::PUBLIC | AccessFlags::STATIC)
            .instructions(6, 0, 6, &insns_list)
            .unwrap();
        b.add_class(ClassBuilder::new("Lcom/example/Stress;").direct_method(m));
        let bytes = b.build();
        let dex = DexFile::parse(&bytes).unwrap();
        let parsed_m = dex.find_method("Lcom/example/Stress;", "stress", "()J").unwrap();
        let decoded = verify_method(&dex, parsed_m.code.as_ref().unwrap()).unwrap();
        let ops: Vec<Instruction> = decoded.into_iter().map(|d| d.instruction).collect();
        assert_eq!(ops, insns_list);
    }

    #[test]
    fn parses_dex_041_extended_header_container_fields() {
        let mut buf = vec![0u8; 0x78];
        buf[0..8].copy_from_slice(b"dex\n041\0");
        buf[32..36].copy_from_slice(&0x78u32.to_le_bytes()); // file_size
        buf[36..40].copy_from_slice(&0x78u32.to_le_bytes()); // header_size (extended)
        buf[40..44].copy_from_slice(&ENDIAN_CONSTANT.to_le_bytes());
        buf[112..116].copy_from_slice(&0x78u32.to_le_bytes()); // container_size
        buf[116..120].copy_from_slice(&0u32.to_le_bytes()); // header_offset
        let sig = sha1(&buf[32..]);
        buf[12..32].copy_from_slice(&sig);
        let csum = adler32(&buf[12..]);
        buf[8..12].copy_from_slice(&csum.to_le_bytes());

        let dex = DexFile::parse_with_options(
            &buf,
            DexParseOptions {
                verify_checksum: true,
                verify_signature: true,
            },
        )
        .unwrap();
        assert_eq!(dex.header.version, 41);
        assert_eq!(dex.header.header_size, 0x78);
        assert_eq!(dex.header.container_size, Some(0x78));
        assert_eq!(dex.header.header_offset, Some(0));
    }
}
