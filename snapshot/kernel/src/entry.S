// Trap-frame offsets are checked against repr(C) Rust structures in task.rs.
.text
.global cpu_stack_entry
cpu_stack_entry:
    mov cr3, rdx
    mov rsp, rdi
    mov rdi, rsi
    xor rbp, rbp
    call cpu_main
    ud2
.global load_gdt
load_gdt:
    lgdt [rdi]
    push 8
    lea rax, [rip + 1f]
    push rax
    retfq
1:
    mov ax, 16
    mov ds, ax
    mov es, ax
    mov ss, ax
    xor eax, eax
    mov fs, ax
    ret
.global syscall_entry
syscall_entry:
    swapgs
    mov gs:[16], rsp
    mov rsp, gs:[8]
    push 27
    push qword ptr gs:[16]
    push r11
    push 35
    push rcx
    push 0
    push 128
    jmp syscall_save
.macro save_regs
    push rax
    push rbx
    push rcx
    push rdx
    push rbp
    push rsi
    push rdi
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    cld
    mov rdi, rsp
    sub rsp, 544
    and rsp, -16
    fxsave64 [rsp]
    mov [rsp + 512], rdi
    mov ax, ds
    mov [rsp + 520], ax
    mov ax, es
    mov [rsp + 522], ax
    mov ax, fs
    mov [rsp + 524], ax
    mov ax, gs
    mov [rsp + 526], ax
    mov ecx, 0xc0000100
    rdmsr
    mov [rsp + 528], eax
    mov [rsp + 532], edx
.endm
syscall_save:
    save_regs
    mov rdi, rsp
    // Incoming user RBP is saved in the trap frame; terminate kernel frame walks here.
    xor rbp, rbp
    sti
    call syscall_dispatch
    cli
    mov rdi, rax
    jmp restore_context
interrupt_common:
    test byte ptr [rsp+24], 3
    jz 1f
    swapgs
1:
    save_regs
    // CPL3 #PF is ordinary task work: retain its private stack and capture CR2
    // before STI or migration. All other traps use the permanent scheduler stack.
    cmp qword ptr [rdi+120], 14
    jne 2f
    test byte ptr [rdi+144], 3
    jz 2f
    mov rsi, cr2
    mov rdi, rsp
    // Incoming user RBP is saved in the trap frame; terminate kernel frame walks here.
    xor rbp, rbp
    sti
    call page_fault_dispatch
    cli
    mov rdi, rax
    jmp restore_context
2:
    mov rdi, rsp
    mov rsp, gs:[24]
    // Terminate kernel frame walks at the privilege/stack switch onto scheduler_top.
    xor rbp, rbp
    call interrupt_dispatch
    mov rdi, rax
.global restore_context
restore_context:
    mov rsp, rdi
    fxrstor64 [rsp]
    mov ax, [rsp+520]
    mov ds, ax
    mov ax, [rsp+522]
    mov es, ax
    mov ax, [rsp+524]
    mov fs, ax
    // The selector load may clear FSBASE. Restore the selected thread's base.
    mov eax, [rsp+528]
    mov edx, [rsp+532]
    mov ecx, 0xc0000100
    wrmsr
    // Reloading GS can clear GSBASE. Restore this CPU's trusted base before
    // any further GS access; interrupts are masked and IST fatal paths avoid GS.
    mov rdi, gs:[0]
    mov ax, [rsp+526]
    mov gs, ax
    mov rax, rdi
    mov rdx, rdi
    shr rdx, 32
    mov ecx, 0xc0000101
    wrmsr
    mov rsp, [rsp+512]
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdi
    pop rsi
    pop rbp
    pop rdx
    pop rcx
    pop rbx
    pop rax
    add rsp, 16
    test byte ptr [rsp+8], 3
    jz 1f
    swapgs
1:
    iretq
.global idle_entry
idle_entry:
    cli
    call idle_poll
    cmp rax, 1
    je 2f
    test rax, rax
    jz 3f
    // idle_poll returns a permanent WB monitor address for the opted-in P16.
    // Keep IF clear across entry. Pending and arriving IRQs break MWAIT.
    xor ecx, ecx
    xor edx, edx
    monitor
    mov eax, 0x60
    mov ecx, 1
    mwait
    sti
    jmp idle_woke
3:
    sti
    hlt
.global idle_woke
idle_woke:
    jmp idle_entry
2:
    int 0x41
    jmp idle_entry
// NMI/MCE/double fault use an IST and never depend on GS or acquire locks.
fatal_ist:
    cli
    cld
    lea rsi, [rip + fatal_message]
1:  lodsb
    test al, al
    jz 4f
    mov bl, al
    mov ecx, 100000
2:  mov dx, 0x3fd
    in al, dx
    test al, 0x20
    jnz 3f
    loop 2b
    jmp 4f
3:  mov dx, 0x3f8
    mov al, bl
    out dx, al
    jmp 1b
4:  mov dx, 0xf4
    mov al, 0x11
    out dx, al
5:  hlt
    jmp 5b
.section .rodata
fatal_message: .asciz "\nFATAL IST exception\n"
.text
vector_0:
    push 0
    push 0
    jmp interrupt_common
vector_1:
    push 0
    push 1
    jmp interrupt_common
vector_2:
    jmp fatal_ist
vector_3:
    push 0
    push 3
    jmp interrupt_common
vector_4:
    push 0
    push 4
    jmp interrupt_common
vector_5:
    push 0
    push 5
    jmp interrupt_common
vector_6:
    push 0
    push 6
    jmp interrupt_common
vector_7:
    push 0
    push 7
    jmp interrupt_common
vector_8:
    jmp fatal_ist
vector_9:
    push 0
    push 9
    jmp interrupt_common
vector_10:
    push 10
    jmp interrupt_common
vector_11:
    push 11
    jmp interrupt_common
vector_12:
    push 12
    jmp interrupt_common
vector_13:
    push 13
    jmp interrupt_common
vector_14:
    push 14
    jmp interrupt_common
vector_15:
    push 0
    push 15
    jmp interrupt_common
vector_16:
    push 0
    push 16
    jmp interrupt_common
vector_17:
    push 17
    jmp interrupt_common
vector_18:
    jmp fatal_ist
vector_19:
    push 0
    push 19
    jmp interrupt_common
vector_20:
    push 0
    push 20
    jmp interrupt_common
vector_21:
    push 21
    jmp interrupt_common
vector_22:
    push 0
    push 22
    jmp interrupt_common
vector_23:
    push 0
    push 23
    jmp interrupt_common
vector_24:
    push 0
    push 24
    jmp interrupt_common
vector_25:
    push 0
    push 25
    jmp interrupt_common
vector_26:
    push 0
    push 26
    jmp interrupt_common
vector_27:
    push 0
    push 27
    jmp interrupt_common
vector_28:
    push 0
    push 28
    jmp interrupt_common
vector_29:
    push 29
    jmp interrupt_common
vector_30:
    push 30
    jmp interrupt_common
vector_31:
    push 0
    push 31
    jmp interrupt_common
vector_32:
    push 0
    push 32
    jmp interrupt_common
vector_33:
    push 0
    push 33
    jmp interrupt_common
vector_34:
    push 0
    push 34
    jmp interrupt_common
vector_35:
    push 0
    push 35
    jmp interrupt_common
vector_36:
    push 0
    push 36
    jmp interrupt_common
vector_37:
    push 0
    push 37
    jmp interrupt_common
vector_38:
    push 0
    push 38
    jmp interrupt_common
vector_39:
    push 0
    push 39
    jmp interrupt_common
vector_40:
    push 0
    push 40
    jmp interrupt_common
vector_41:
    push 0
    push 41
    jmp interrupt_common
vector_42:
    push 0
    push 42
    jmp interrupt_common
vector_43:
    push 0
    push 43
    jmp interrupt_common
vector_44:
    push 0
    push 44
    jmp interrupt_common
vector_45:
    push 0
    push 45
    jmp interrupt_common
vector_46:
    push 0
    push 46
    jmp interrupt_common
vector_47:
    push 0
    push 47
    jmp interrupt_common
vector_48:
    push 0
    push 48
    jmp interrupt_common
vector_49:
    push 0
    push 49
    jmp interrupt_common
vector_50:
    push 0
    push 50
    jmp interrupt_common
vector_51:
    push 0
    push 51
    jmp interrupt_common
vector_52:
    push 0
    push 52
    jmp interrupt_common
vector_53:
    push 0
    push 53
    jmp interrupt_common
vector_54:
    push 0
    push 54
    jmp interrupt_common
vector_55:
    push 0
    push 55
    jmp interrupt_common
vector_56:
    push 0
    push 56
    jmp interrupt_common
vector_57:
    push 0
    push 57
    jmp interrupt_common
vector_58:
    push 0
    push 58
    jmp interrupt_common
vector_59:
    push 0
    push 59
    jmp interrupt_common
vector_60:
    push 0
    push 60
    jmp interrupt_common
vector_61:
    push 0
    push 61
    jmp interrupt_common
vector_62:
    push 0
    push 62
    jmp interrupt_common
vector_63:
    push 0
    push 63
    jmp interrupt_common
vector_64:
    push 0
    push 64
    jmp interrupt_common
vector_65:
    push 0
    push 65
    jmp interrupt_common
vector_66:
    push 0
    push 66
    jmp interrupt_common
vector_67:
    push 0
    push 67
    jmp interrupt_common
vector_68:
    push 0
    push 68
    jmp interrupt_common
vector_69:
    push 0
    push 69
    jmp interrupt_common
vector_70:
    push 0
    push 70
    jmp interrupt_common
vector_71:
    push 0
    push 71
    jmp interrupt_common
vector_72:
    push 0
    push 72
    jmp interrupt_common
vector_73:
    push 0
    push 73
    jmp interrupt_common
vector_74:
    push 0
    push 74
    jmp interrupt_common
vector_75:
    push 0
    push 75
    jmp interrupt_common
vector_76:
    push 0
    push 76
    jmp interrupt_common
vector_77:
    push 0
    push 77
    jmp interrupt_common
vector_78:
    push 0
    push 78
    jmp interrupt_common
vector_79:
    push 0
    push 79
    jmp interrupt_common
vector_80:
    push 0
    push 80
    jmp interrupt_common
vector_81:
    push 0
    push 81
    jmp interrupt_common
vector_82:
    push 0
    push 82
    jmp interrupt_common
vector_83:
    push 0
    push 83
    jmp interrupt_common
vector_84:
    push 0
    push 84
    jmp interrupt_common
vector_85:
    push 0
    push 85
    jmp interrupt_common
vector_86:
    push 0
    push 86
    jmp interrupt_common
vector_87:
    push 0
    push 87
    jmp interrupt_common
vector_88:
    push 0
    push 88
    jmp interrupt_common
vector_89:
    push 0
    push 89
    jmp interrupt_common
vector_90:
    push 0
    push 90
    jmp interrupt_common
vector_91:
    push 0
    push 91
    jmp interrupt_common
vector_92:
    push 0
    push 92
    jmp interrupt_common
vector_93:
    push 0
    push 93
    jmp interrupt_common
vector_94:
    push 0
    push 94
    jmp interrupt_common
vector_95:
    push 0
    push 95
    jmp interrupt_common
vector_96:
    push 0
    push 96
    jmp interrupt_common
vector_97:
    push 0
    push 97
    jmp interrupt_common
vector_98:
    push 0
    push 98
    jmp interrupt_common
vector_99:
    push 0
    push 99
    jmp interrupt_common
vector_100:
    push 0
    push 100
    jmp interrupt_common
vector_101:
    push 0
    push 101
    jmp interrupt_common
vector_102:
    push 0
    push 102
    jmp interrupt_common
vector_103:
    push 0
    push 103
    jmp interrupt_common
vector_104:
    push 0
    push 104
    jmp interrupt_common
vector_105:
    push 0
    push 105
    jmp interrupt_common
vector_106:
    push 0
    push 106
    jmp interrupt_common
vector_107:
    push 0
    push 107
    jmp interrupt_common
vector_108:
    push 0
    push 108
    jmp interrupt_common
vector_109:
    push 0
    push 109
    jmp interrupt_common
vector_110:
    push 0
    push 110
    jmp interrupt_common
vector_111:
    push 0
    push 111
    jmp interrupt_common
vector_112:
    push 0
    push 112
    jmp interrupt_common
vector_113:
    push 0
    push 113
    jmp interrupt_common
vector_114:
    push 0
    push 114
    jmp interrupt_common
vector_115:
    push 0
    push 115
    jmp interrupt_common
vector_116:
    push 0
    push 116
    jmp interrupt_common
vector_117:
    push 0
    push 117
    jmp interrupt_common
vector_118:
    push 0
    push 118
    jmp interrupt_common
vector_119:
    push 0
    push 119
    jmp interrupt_common
vector_120:
    push 0
    push 120
    jmp interrupt_common
vector_121:
    push 0
    push 121
    jmp interrupt_common
vector_122:
    push 0
    push 122
    jmp interrupt_common
vector_123:
    push 0
    push 123
    jmp interrupt_common
vector_124:
    push 0
    push 124
    jmp interrupt_common
vector_125:
    push 0
    push 125
    jmp interrupt_common
vector_126:
    push 0
    push 126
    jmp interrupt_common
vector_127:
    push 0
    push 127
    jmp interrupt_common
vector_128:
    push 0
    push 128
    jmp interrupt_common
vector_129:
    push 0
    push 129
    jmp interrupt_common
vector_130:
    push 0
    push 130
    jmp interrupt_common
vector_131:
    push 0
    push 131
    jmp interrupt_common
vector_132:
    push 0
    push 132
    jmp interrupt_common
vector_133:
    push 0
    push 133
    jmp interrupt_common
vector_134:
    push 0
    push 134
    jmp interrupt_common
vector_135:
    push 0
    push 135
    jmp interrupt_common
vector_136:
    push 0
    push 136
    jmp interrupt_common
vector_137:
    push 0
    push 137
    jmp interrupt_common
vector_138:
    push 0
    push 138
    jmp interrupt_common
vector_139:
    push 0
    push 139
    jmp interrupt_common
vector_140:
    push 0
    push 140
    jmp interrupt_common
vector_141:
    push 0
    push 141
    jmp interrupt_common
vector_142:
    push 0
    push 142
    jmp interrupt_common
vector_143:
    push 0
    push 143
    jmp interrupt_common
vector_144:
    push 0
    push 144
    jmp interrupt_common
vector_145:
    push 0
    push 145
    jmp interrupt_common
vector_146:
    push 0
    push 146
    jmp interrupt_common
vector_147:
    push 0
    push 147
    jmp interrupt_common
vector_148:
    push 0
    push 148
    jmp interrupt_common
vector_149:
    push 0
    push 149
    jmp interrupt_common
vector_150:
    push 0
    push 150
    jmp interrupt_common
vector_151:
    push 0
    push 151
    jmp interrupt_common
vector_152:
    push 0
    push 152
    jmp interrupt_common
vector_153:
    push 0
    push 153
    jmp interrupt_common
vector_154:
    push 0
    push 154
    jmp interrupt_common
vector_155:
    push 0
    push 155
    jmp interrupt_common
vector_156:
    push 0
    push 156
    jmp interrupt_common
vector_157:
    push 0
    push 157
    jmp interrupt_common
vector_158:
    push 0
    push 158
    jmp interrupt_common
vector_159:
    push 0
    push 159
    jmp interrupt_common
vector_160:
    push 0
    push 160
    jmp interrupt_common
vector_161:
    push 0
    push 161
    jmp interrupt_common
vector_162:
    push 0
    push 162
    jmp interrupt_common
vector_163:
    push 0
    push 163
    jmp interrupt_common
vector_164:
    push 0
    push 164
    jmp interrupt_common
vector_165:
    push 0
    push 165
    jmp interrupt_common
vector_166:
    push 0
    push 166
    jmp interrupt_common
vector_167:
    push 0
    push 167
    jmp interrupt_common
vector_168:
    push 0
    push 168
    jmp interrupt_common
vector_169:
    push 0
    push 169
    jmp interrupt_common
vector_170:
    push 0
    push 170
    jmp interrupt_common
vector_171:
    push 0
    push 171
    jmp interrupt_common
vector_172:
    push 0
    push 172
    jmp interrupt_common
vector_173:
    push 0
    push 173
    jmp interrupt_common
vector_174:
    push 0
    push 174
    jmp interrupt_common
vector_175:
    push 0
    push 175
    jmp interrupt_common
vector_176:
    push 0
    push 176
    jmp interrupt_common
vector_177:
    push 0
    push 177
    jmp interrupt_common
vector_178:
    push 0
    push 178
    jmp interrupt_common
vector_179:
    push 0
    push 179
    jmp interrupt_common
vector_180:
    push 0
    push 180
    jmp interrupt_common
vector_181:
    push 0
    push 181
    jmp interrupt_common
vector_182:
    push 0
    push 182
    jmp interrupt_common
vector_183:
    push 0
    push 183
    jmp interrupt_common
vector_184:
    push 0
    push 184
    jmp interrupt_common
vector_185:
    push 0
    push 185
    jmp interrupt_common
vector_186:
    push 0
    push 186
    jmp interrupt_common
vector_187:
    push 0
    push 187
    jmp interrupt_common
vector_188:
    push 0
    push 188
    jmp interrupt_common
vector_189:
    push 0
    push 189
    jmp interrupt_common
vector_190:
    push 0
    push 190
    jmp interrupt_common
vector_191:
    push 0
    push 191
    jmp interrupt_common
vector_192:
    push 0
    push 192
    jmp interrupt_common
vector_193:
    push 0
    push 193
    jmp interrupt_common
vector_194:
    push 0
    push 194
    jmp interrupt_common
vector_195:
    push 0
    push 195
    jmp interrupt_common
vector_196:
    push 0
    push 196
    jmp interrupt_common
vector_197:
    push 0
    push 197
    jmp interrupt_common
vector_198:
    push 0
    push 198
    jmp interrupt_common
vector_199:
    push 0
    push 199
    jmp interrupt_common
vector_200:
    push 0
    push 200
    jmp interrupt_common
vector_201:
    push 0
    push 201
    jmp interrupt_common
vector_202:
    push 0
    push 202
    jmp interrupt_common
vector_203:
    push 0
    push 203
    jmp interrupt_common
vector_204:
    push 0
    push 204
    jmp interrupt_common
vector_205:
    push 0
    push 205
    jmp interrupt_common
vector_206:
    push 0
    push 206
    jmp interrupt_common
vector_207:
    push 0
    push 207
    jmp interrupt_common
vector_208:
    push 0
    push 208
    jmp interrupt_common
vector_209:
    push 0
    push 209
    jmp interrupt_common
vector_210:
    push 0
    push 210
    jmp interrupt_common
vector_211:
    push 0
    push 211
    jmp interrupt_common
vector_212:
    push 0
    push 212
    jmp interrupt_common
vector_213:
    push 0
    push 213
    jmp interrupt_common
vector_214:
    push 0
    push 214
    jmp interrupt_common
vector_215:
    push 0
    push 215
    jmp interrupt_common
vector_216:
    push 0
    push 216
    jmp interrupt_common
vector_217:
    push 0
    push 217
    jmp interrupt_common
vector_218:
    push 0
    push 218
    jmp interrupt_common
vector_219:
    push 0
    push 219
    jmp interrupt_common
vector_220:
    push 0
    push 220
    jmp interrupt_common
vector_221:
    push 0
    push 221
    jmp interrupt_common
vector_222:
    push 0
    push 222
    jmp interrupt_common
vector_223:
    push 0
    push 223
    jmp interrupt_common
vector_224:
    push 0
    push 224
    jmp interrupt_common
vector_225:
    push 0
    push 225
    jmp interrupt_common
vector_226:
    push 0
    push 226
    jmp interrupt_common
vector_227:
    push 0
    push 227
    jmp interrupt_common
vector_228:
    push 0
    push 228
    jmp interrupt_common
vector_229:
    push 0
    push 229
    jmp interrupt_common
vector_230:
    push 0
    push 230
    jmp interrupt_common
vector_231:
    push 0
    push 231
    jmp interrupt_common
vector_232:
    push 0
    push 232
    jmp interrupt_common
vector_233:
    push 0
    push 233
    jmp interrupt_common
vector_234:
    push 0
    push 234
    jmp interrupt_common
vector_235:
    push 0
    push 235
    jmp interrupt_common
vector_236:
    push 0
    push 236
    jmp interrupt_common
vector_237:
    push 0
    push 237
    jmp interrupt_common
vector_238:
    push 0
    push 238
    jmp interrupt_common
vector_239:
    push 0
    push 239
    jmp interrupt_common
vector_240:
    push 0
    push 240
    jmp interrupt_common
vector_241:
    push 0
    push 241
    jmp interrupt_common
vector_242:
    push 0
    push 242
    jmp interrupt_common
vector_243:
    push 0
    push 243
    jmp interrupt_common
vector_244:
    push 0
    push 244
    jmp interrupt_common
vector_245:
    push 0
    push 245
    jmp interrupt_common
vector_246:
    push 0
    push 246
    jmp interrupt_common
vector_247:
    push 0
    push 247
    jmp interrupt_common
vector_248:
    push 0
    push 248
    jmp interrupt_common
vector_249:
    push 0
    push 249
    jmp interrupt_common
vector_250:
    push 0
    push 250
    jmp interrupt_common
vector_251:
    push 0
    push 251
    jmp interrupt_common
vector_252:
    push 0
    push 252
    jmp interrupt_common
vector_253:
    push 0
    push 253
    jmp interrupt_common
vector_254:
    push 0
    push 254
    jmp interrupt_common
vector_255:
    push 0
    push 255
    jmp interrupt_common

.section .rodata
.global vector_table
vector_table:
    .quad vector_0
    .quad vector_1
    .quad vector_2
    .quad vector_3
    .quad vector_4
    .quad vector_5
    .quad vector_6
    .quad vector_7
    .quad vector_8
    .quad vector_9
    .quad vector_10
    .quad vector_11
    .quad vector_12
    .quad vector_13
    .quad vector_14
    .quad vector_15
    .quad vector_16
    .quad vector_17
    .quad vector_18
    .quad vector_19
    .quad vector_20
    .quad vector_21
    .quad vector_22
    .quad vector_23
    .quad vector_24
    .quad vector_25
    .quad vector_26
    .quad vector_27
    .quad vector_28
    .quad vector_29
    .quad vector_30
    .quad vector_31
    .quad vector_32
    .quad vector_33
    .quad vector_34
    .quad vector_35
    .quad vector_36
    .quad vector_37
    .quad vector_38
    .quad vector_39
    .quad vector_40
    .quad vector_41
    .quad vector_42
    .quad vector_43
    .quad vector_44
    .quad vector_45
    .quad vector_46
    .quad vector_47
    .quad vector_48
    .quad vector_49
    .quad vector_50
    .quad vector_51
    .quad vector_52
    .quad vector_53
    .quad vector_54
    .quad vector_55
    .quad vector_56
    .quad vector_57
    .quad vector_58
    .quad vector_59
    .quad vector_60
    .quad vector_61
    .quad vector_62
    .quad vector_63
    .quad vector_64
    .quad vector_65
    .quad vector_66
    .quad vector_67
    .quad vector_68
    .quad vector_69
    .quad vector_70
    .quad vector_71
    .quad vector_72
    .quad vector_73
    .quad vector_74
    .quad vector_75
    .quad vector_76
    .quad vector_77
    .quad vector_78
    .quad vector_79
    .quad vector_80
    .quad vector_81
    .quad vector_82
    .quad vector_83
    .quad vector_84
    .quad vector_85
    .quad vector_86
    .quad vector_87
    .quad vector_88
    .quad vector_89
    .quad vector_90
    .quad vector_91
    .quad vector_92
    .quad vector_93
    .quad vector_94
    .quad vector_95
    .quad vector_96
    .quad vector_97
    .quad vector_98
    .quad vector_99
    .quad vector_100
    .quad vector_101
    .quad vector_102
    .quad vector_103
    .quad vector_104
    .quad vector_105
    .quad vector_106
    .quad vector_107
    .quad vector_108
    .quad vector_109
    .quad vector_110
    .quad vector_111
    .quad vector_112
    .quad vector_113
    .quad vector_114
    .quad vector_115
    .quad vector_116
    .quad vector_117
    .quad vector_118
    .quad vector_119
    .quad vector_120
    .quad vector_121
    .quad vector_122
    .quad vector_123
    .quad vector_124
    .quad vector_125
    .quad vector_126
    .quad vector_127
    .quad vector_128
    .quad vector_129
    .quad vector_130
    .quad vector_131
    .quad vector_132
    .quad vector_133
    .quad vector_134
    .quad vector_135
    .quad vector_136
    .quad vector_137
    .quad vector_138
    .quad vector_139
    .quad vector_140
    .quad vector_141
    .quad vector_142
    .quad vector_143
    .quad vector_144
    .quad vector_145
    .quad vector_146
    .quad vector_147
    .quad vector_148
    .quad vector_149
    .quad vector_150
    .quad vector_151
    .quad vector_152
    .quad vector_153
    .quad vector_154
    .quad vector_155
    .quad vector_156
    .quad vector_157
    .quad vector_158
    .quad vector_159
    .quad vector_160
    .quad vector_161
    .quad vector_162
    .quad vector_163
    .quad vector_164
    .quad vector_165
    .quad vector_166
    .quad vector_167
    .quad vector_168
    .quad vector_169
    .quad vector_170
    .quad vector_171
    .quad vector_172
    .quad vector_173
    .quad vector_174
    .quad vector_175
    .quad vector_176
    .quad vector_177
    .quad vector_178
    .quad vector_179
    .quad vector_180
    .quad vector_181
    .quad vector_182
    .quad vector_183
    .quad vector_184
    .quad vector_185
    .quad vector_186
    .quad vector_187
    .quad vector_188
    .quad vector_189
    .quad vector_190
    .quad vector_191
    .quad vector_192
    .quad vector_193
    .quad vector_194
    .quad vector_195
    .quad vector_196
    .quad vector_197
    .quad vector_198
    .quad vector_199
    .quad vector_200
    .quad vector_201
    .quad vector_202
    .quad vector_203
    .quad vector_204
    .quad vector_205
    .quad vector_206
    .quad vector_207
    .quad vector_208
    .quad vector_209
    .quad vector_210
    .quad vector_211
    .quad vector_212
    .quad vector_213
    .quad vector_214
    .quad vector_215
    .quad vector_216
    .quad vector_217
    .quad vector_218
    .quad vector_219
    .quad vector_220
    .quad vector_221
    .quad vector_222
    .quad vector_223
    .quad vector_224
    .quad vector_225
    .quad vector_226
    .quad vector_227
    .quad vector_228
    .quad vector_229
    .quad vector_230
    .quad vector_231
    .quad vector_232
    .quad vector_233
    .quad vector_234
    .quad vector_235
    .quad vector_236
    .quad vector_237
    .quad vector_238
    .quad vector_239
    .quad vector_240
    .quad vector_241
    .quad vector_242
    .quad vector_243
    .quad vector_244
    .quad vector_245
    .quad vector_246
    .quad vector_247
    .quad vector_248
    .quad vector_249
    .quad vector_250
    .quad vector_251
    .quad vector_252
    .quad vector_253
    .quad vector_254
    .quad vector_255
