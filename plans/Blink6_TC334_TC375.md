# Blink6: Infineon AURIX TC334 Lite and TC375 Lite

**Revision:** 1.0 | **Date:** 2027-01-01 | **Status:** Design and build guide; hardware execution pending

## 1. Purpose and scope

Blink6 drives six external LEDs from a single seven-contact harness. The same application code, LED order and physical connector are used on both AURIX TC3xx evaluation boards. The example is intended as a first GPIO, compiler, startup and pin-level SIL/HIL regression test for the TriCore TC1.6.2 architecture.

| Board | MCU | Core architecture | MCU reference | Package |
|---|---|---|---|---|
| KIT_A2G_TC334_LITE | TC334 | TC1.6.2P | U6 | 144-pin QFP |
| KIT_A2G_TC375_LITE | TC375 | TC1.6.2P | U6 | 176-pin QFP |

Use CPU0 on both targets. The TC375's other application cores may execute their normal startup synchronization and then remain idle; they must not configure or write the six GPIOs. Lockstep checker cores are not independent application cores. Use the correct startup files, device headers and linker script for each MCU. The common instruction set does not make the two firmware images interchangeable.

## 2. Connector, pin and pad mapping

The mappings below are taken from Infineon's board manuals, Figure 5 (connector assignments) and Figure 11 (CPU schematic). TC334 uses manual revision V1.1, pages 15 and 23; TC375 uses revision V2.2, pages 16 and 23. Both boards expose the same seven consecutive contacts in the even-numbered row of X2. The physical MCU package pin numbers differ.

`Pin` is the board connector contact number. `Pad` is the canonical logical MCU I/O name for the SIL peripheral model. `U6 pin` is the physical package terminal from the schematic, not a GPIO index. Ground is a board net rather than a uniquely addressable GPIO pad.

| External LED / signal | Pattern bit | TC334 connector | TC334 pin | TC334 pad | TC334 U6 pin | TC375 connector | TC375 pin | TC375 pad | TC375 U6 pin |
|---|---:|---|---:|---|---:|---|---:|---|---:|
| LED1 | 0 | X2 | 28 | P33.0 | 56 | X2 | 28 | P33.0 | 70 |
| LED2 | 1 | X2 | 30 | P33.2 | 58 | X2 | 30 | P33.2 | 72 |
| LED3 | 2 | X2 | 32 | P33.4 | 60 | X2 | 32 | P33.4 | 74 |
| LED4 | 3 | X2 | 34 | P33.6 | 62 | X2 | 34 | P33.6 | 76 |
| LED5 | 4 | X2 | 36 | P33.8 | 64 | X2 | 36 | P33.8 | 78 |
| LED6 | 5 | X2 | 38 | P33.10 | 66 | X2 | 38 | P33.10 | 80 |
| Common ground | N/A | X2 | 40 | GND | Multiple VSS terminals | X2 | 40 | GND | Multiple VSS terminals |

**Shared net:** P33.8 is also routed to Shield2Go slot 1 RXD. Leave that slot unpopulated or ensure no attached device drives or loads that signal. Reserve all six pads exclusively for Blink6. Do not confuse the external LED1/LED2 identifiers with the existing board LEDs on P00.5/P00.6, which remain unchanged by Blink6.

### 2.1 Connector orientation

Viewed as in the manufacturer connector diagrams, the end of X2 is shown below. The drawing is rotated so that ground is on the right; it is not a claim about absolute left/right orientation of a powered board. Use the PCB markings and identify X2 pin 40 before installing the harness.

```text
X2, final seven rows, rotated 90 degrees:

           AN0     P33.1   P33.3   P33.5   P33.7   P33.9   +3V3
Odd row    [27]    [29]    [31]    [33]    [35]    [37]    [39]
Even row   [28]    [30]    [32]    [34]    [36]    [38]    [40]
           P33.0   P33.2   P33.4   P33.6   P33.8   P33.10  GND
           LED1    LED2    LED3    LED4    LED5    LED6    GND
           |<------------ 1 x 7 LED harness ------------->|
```

**Do not** connect to the odd row; pin 39 is +3.3 V, not ground. X2 is a 2 x 20, 2.54 mm pitch header footprint. If the board arrives without mating headers installed, fit a suitable connector or solder a header with power removed. A polarized or marked harness is preferred.

## 3. Hardware construction

### 3.1 Bill of materials

| Quantity | Item | Specification |
|---:|---|---|
| 1 | Evaluation board | Either of the two kits above |
| 6 | LEDs | High-efficiency red or low-forward-voltage indicator LEDs |
| 6 | Resistors | 470 ohm, 1/8 W or greater, one per LED |
| 1 | Connector/harness | 1 x 7, 2.54 mm pitch, mating X2 |
| 1 | USB cable | Data-capable cable for board power/debug |
| Optional | Logic analyzer | Six channels plus ground, 3.3 V logic compatible |

Each LED is independently current limited. Connect the anode toward its GPIO through the resistor, and join all six cathodes to X2.40. A low forward-voltage LED at 1.8 V draws approximately (3.3 - 1.8)/470 = 3.2 mA if the pad reaches 3.3 V. Six such LEDs draw approximately 19 mA total. These are estimates, not guaranteed drive ratings: check the actual pad driver current, VOH and aggregate port/package limits in the device datasheet. If limits are uncertain, start with 1 kΩ resistors or use a buffer. Do not connect 5 V to any GPIO.

```text
X2.28 / P33.0  --- R1 470R --- |>| ---+
X2.30 / P33.2  --- R2 470R --- |>| ---+
X2.32 / P33.4  --- R3 470R --- |>| ---+
X2.34 / P33.6  --- R4 470R --- |>| ---+--- X2.40 / GND
X2.36 / P33.8  --- R5 470R --- |>| ---+
X2.38 / P33.10 --- R6 470R --- |>| ---+
                    anode -> cathode
```

Power off while wiring. Check continuity of the common cathode and verify each resistor and LED polarity. Ensure there is no short between neighboring pins. Connect the logic analyzer in parallel, with a common ground and high-impedance inputs. Do not drive these nets from the logic analyzer or another peripheral.

## 4. Functional behavior

The default example is a repeating six-bit binary counter. LED1 is the least significant bit. The counter starts at zero, advances once every 500 ms, and wraps after 63. Each GPIO is a general-purpose push-pull output; an electrically high output lights its LED. The GPIO register write is a single masked OMR write for each pattern.

| Step | Counter (hex) | LED6..LED1 | Illuminated external LEDs |
|---:|---|---|---|
| 0 | 0x00 | 000000 | None |
| 1 | 0x01 | 000001 | LED1 |
| 2 | 0x02 | 000010 | LED2 |
| 3 | 0x03 | 000011 | LED2, LED1 |
| 4 | 0x04 | 000100 | LED3 |
| 32 | 0x20 | 100000 | LED6 |
| 63 | 0x3F | 111111 | All |
| 64 | 0x00 | 000000 | None |

At the nominal 500 ms step interval:

| LED | Port bit | Mask | High duration | Full period | Frequency |
|---|---:|---|---:|---:|---:|
| LED1 | 0 | 0x0001 | 0.5 s | 1 s | 1 Hz |
| LED2 | 2 | 0x0004 | 1 s | 2 s | 0.5 Hz |
| LED3 | 4 | 0x0010 | 2 s | 4 s | 0.25 Hz |
| LED4 | 6 | 0x0040 | 4 s | 8 s | 0.125 Hz |
| LED5 | 8 | 0x0100 | 8 s | 16 s | 0.0625 Hz |
| LED6 | 10 | 0x0400 | 16 s | 32 s | 0.03125 Hz |

All have a nominal 50% duty cycle. This is software-timed GPIO, not six hardware PWM channels. A future PWM variant requires an independent GTM/CCU6 pin-mux audit. For an initial fast logic-analyzer or SIL smoke test, build with `BLINK6_STEP_MS=10` and record that parameter in the test manifest. Busy-wait execution adds a small overhead; do not interpret the timing as hard real-time scheduling accuracy.

## 5. Firmware implementation

Use the device-matched Infineon startup and iLLD files from the official board-specific Blinky_LED example. The following application code is independent of the two package pin layouts. It relies on the normal vendor clock and system timer initialization.

To minimize changes to the existing example's build system, keep its `Blinky_LED.c`, `Blinky_LED.h`, and `Cpu0_Main.c` filenames. Preserve original copyright and license notices. Replace only the application implementation in `Blinky_LED.c` with the following body. Keep the existing `initLED()` and `blinkLED()` calls in `core0_main()`; do not replace the startup, watchdog setup, `_init` hook (where supplied), or multicore synchronization.

```c
#include <stdint.h>
#include "IfxPort.h"
#include "Bsp.h"

#ifndef BLINK6_STEP_MS
#define BLINK6_STEP_MS 500U
#endif

#if BLINK6_STEP_MS < 1
#error BLINK6_STEP_MS must be positive
#endif

#define BLINK6_PORT_MASK UINT32_C(0x0555)
#define BLINK6_VALUE_MASK UINT32_C(0x003F)

static uint32_t g_blink6_count;

static uint32_t Blink6_Expand(uint32_t pattern)
{
    uint32_t bits = 0U;
    for (unsigned int i = 0U; i < 6U; ++i)
    {
        bits |= ((pattern >> i) & 1U) << (2U * i);
    }
    return bits;
}

void Blink6_Write(uint32_t pattern)
{
    uint32_t set = Blink6_Expand(pattern & BLINK6_VALUE_MASK);
    uint32_t clear = BLINK6_PORT_MASK & ~set;

    /* OMR PS[15:0] sets, PCL[31:16] clears. No overlap. */
    MODULE_P33.OMR.U = set | (clear << 16U);
}

void initLED(void)
{
    /* Preload the output latches low before enabling drivers. */
    Blink6_Write(0U);
    for (unsigned int i = 0U; i < 6U; ++i)
    {
        uint8 pin = (uint8)(2U * i);
        IfxPort_setPinPadDriver(&MODULE_P33, pin,
                              IfxPort_PadDriver_cmosAutomotiveSpeed1);
        IfxPort_setPinModeOutput(&MODULE_P33, pin,
                                IfxPort_OutputMode_pushPull,
                                IfxPort_OutputIdx_general);
    }
    g_blink6_count = 0U;
}

void blinkLED(void)
{
    Blink6_Write(g_blink6_count);
    waitTime(IfxStm_getTicksFromMilliseconds(BSP_DEFAULT_TIMER,
                                            BLINK6_STEP_MS));
    g_blink6_count = (g_blink6_count + 1U) & BLINK6_VALUE_MASK;
}
```

If an external test module needs to call `Blink6_Write()`, add its declaration to `Blinky_LED.h` with `<stdint.h>` included. Otherwise it may be made `static`. Ensure `IfxPort_setPinPadDriver()` and its selected pad-driver enum are present in the iLLD revision you use. The vendor iLLD handles the protected pad configuration sequence; do not manually disable ENDINIT across unrelated application code.

The sample vendor startup may disable CPU and safety watchdogs for demonstration. That is acceptable only for this isolated laboratory example, not production safety firmware. For a watchdog-enabled variant, service the watchdog according to its configured timing and use an appropriate timer-driven application loop.

## 6. Build and flash instructions

### 6.1 Establish a known-good board-specific baseline

Official repository: <https://github.com/Infineon/AURIX_code_examples>

```bash
git clone --depth=1 --filter=blob:none --no-checkout \
    https://github.com/Infineon/AURIX_code_examples.git
cd AURIX_code_examples
git sparse-checkout init --no-cone
git sparse-checkout set --no-cone \
    '/code_examples/*Blinky*TC334*/' \
    '/code_examples/*Blinky*TC375*/'
git checkout master
find code_examples -maxdepth 1 -type d -iname '*Blinky*'
git rev-parse HEAD
```

Select the project that explicitly names the intended board. The historical names are `Blinky_LED_1_KIT_TC334_LK` and `Blinky_LED_1_KIT_TC375_LK`; confirm their availability at your pinned revision. The TC334 historical example is independently identified by the GNU sample repository below. A live retrieval of the individual official example folders was unsuccessful during preparation, so use the repository index or the import facility rather than assuming those paths remain unchanged.

1. Import the appropriate project in AURIX Development Studio (ADS) using its Infineon project import function.
2. Build and run the original onboard LED demo first, before changing the firmware.
3. Duplicate the project as `Blink6_TC334` or `Blink6_TC375`, preserving its device-specific startup, interrupt vectors, trap tables, CSA regions, clock settings and linker configuration.
4. Apply section 5. Rebuild, connect USB miniWiggler, select the matching target in the debug configuration and program only the application flash image. Do not overwrite UCB, boot configuration or protection regions.
5. Resume CPU0 from the initial debugger stop. Observe the six external LEDs and verify the sequence. On TC375 retain the correct startup synchronization for other enabled cores.

ADS is the vendor-provided baseline path; its compiler/debug tools are not necessarily FOSS or available natively on Linux. This step is optional if a validated command-line programmer and build system already exist.

### 6.2 Linux command-line reference build (TC334)

The NoMore201 project is an existing GCC/CMake adaptation of Infineon's TC334 blinky. Its repository documents the command-line build, includes TC33x startup and linker configuration, and generates an ELF, map and Intel HEX file. Start from this project to avoid inventing a linker script or build configuration.

```bash
sudo apt-get install build-essential git cmake ninja-build
# Download and extract a Linux TriCore GNU toolchain from:
# https://github.com/NoMore201/tricore-gcc-toolchain/releases/latest
# Set this to the actual extracted toolchain bin directory:
export PATH="/path/to/tricore-toolchain/bin:$PATH"
tricore-elf-gcc --version
tricore-elf-gcc -mtc162 -dM -E -x c /dev/null > tricore-predefines.txt

git clone https://github.com/NoMore201/aurix-cmake-code-sample.git Blink6_TC334
cd Blink6_TC334
git rev-parse HEAD
cmake --preset debug
cmake --build out/debug
```

The upstream preset uses `-mtc162` and GNU target tools `tricore-elf-gcc` and `tricore-elf-g++`. After building the original reference sample, edit `src/Blinky_LED.c` per section 5 and rebuild:

```bash
cmake --build out/debug
tricore-elf-readelf -h -S -l out/debug/src/aurix_sample_tc33x.elf
tricore-elf-objdump -d out/debug/src/aurix_sample_tc33x.elf > blink6.dis
ls -l out/debug/src/aurix_sample_tc33x.{elf,hex,map}
```

The filenames above are those configured by the upstream project. The example uses a GNU-format `.lsl` file as its linker script; do not substitute TASKING-format LSL without conversion. Retain the upstream compiler compatibility definitions only where they are validated for the actual compiler.

### 6.3 Makefile command-line interface (TC334)

For a uniform workflow, the following optional top-level Makefile wraps the existing validated build configuration. This is a GNU Make entry point over CMake, not a standalone replacement for its dependency graph. Save it in the cloned project as `Makefile`; recipes require literal TABs.

```makefile
.PHONY: all configure clean inspect
BUILD := out/make-debug
ELF := $(BUILD)/src/aurix_sample_tc33x.elf

all: configure
	$(MAKE) -C $(BUILD)

configure:
	cmake --preset debug -G "Unix Makefiles" -B $(BUILD)

inspect: all
	tricore-elf-readelf -h -S -l $(ELF)
	tricore-elf-objdump -d $(ELF) > $(BUILD)/blink6.dis

clean:
	$(RM) -r $(BUILD)
```

```bash
make -j"$(nproc)"
make inspect
```

A pure Makefile migration should reproduce the full compiler invocation, include paths, startup inputs, linker options and libraries from the working board-specific build before removing CMake. Do not simplify away critical startup or CSA sections.

### 6.4 TC375 Linux port and LLVM migration

The TC334 GNU sample is **not** a drop-in TC375 build. Use the TC375 official example or the TC37A base framework in <https://github.com/Infineon/illd_release_tc3x/tree/main/examples/BaseFramework_TC37A> as the device-specific source baseline. Integrate the matching iLLD release as directed in the repository README.

For a TC375 GNU port:

- Keep the TC37x SFR headers, startup, vector tables, CPU0/1/2 startup and memory configuration. Select the correct device derivative and stepping.
- Use a GNU-compatible linker script for TC375; retain boot entry, CSA, stacks, per-core local/global memory mapping and required initialization sections. Audit these against the TC37x appendix.
- Adapt the compiler abstraction layer to the chosen GNU compiler and use `-mtc162` for the NoMore201 toolchain. Do not infer option compatibility from commercial toolchains.
- Reuse `Blinky_LED.c` verbatim. Compile and link the original TC375 board demo before substituting Blink6.
- Produce separate outputs such as `Blink6_TC375.elf`, `.hex`, `.map` and `.dis`.

For future LLVM acceptance, use the proposed compiler interface from the TriCore SRS, once implemented (these switches are requirements, not claims about current upstream LLVM):

```bash
clang --target=tricore-unknown-none-eabi -mcpu=tc334 -ffreestanding -O2 -c Blinky_LED.c [device include flags]
clang --target=tricore-unknown-none-eabi -mcpu=tc375 -ffreestanding -O2 -c Blinky_LED.c [device include flags]
```

The bracketed include arguments are placeholders. The full application must be linked with matching startup and runtime objects, and the compiler's iLLD compatibility layer must support vendor intrinsics and attributes. Compare the final ELF and pad traces to the known-good GNU build, not to its raw binary contents.

### 6.5 Flash programming on Linux

Compiler availability does not establish flash/debug support. Use ADS, a validated external DAP programmer, or an independently validated Linux miniWiggler tool. The experimental <https://github.com/tricore-oss/openocd> is a candidate, not a verified flashing workflow for these boards. No specific OpenOCD target file, flash bank or `make flash` command is asserted here because successful programming of these board revisions has not been established. Retain the ELF for SIL even when hardware programming is unavailable.

## 7. SIL board model update

### 7.1 Machine-readable pin mapping

Use the following TSV schema as an importable manifest or translate it into the existing simulator's pin registry. These board IDs and net identifiers are proposed naming conventions, not claims about an existing schema. `package_pin` is null for the board ground connection, since it joins multiple VSS terminals.

```tsv
board_id	chip	connector	pin	pad	package_pin	net	role	active_level
KIT_A2G_TC334_LITE	TC334	X2	28	P33.0	56	blink6.led1	gpio_output	high
KIT_A2G_TC334_LITE	TC334	X2	30	P33.2	58	blink6.led2	gpio_output	high
KIT_A2G_TC334_LITE	TC334	X2	32	P33.4	60	blink6.led3	gpio_output	high
KIT_A2G_TC334_LITE	TC334	X2	34	P33.6	62	blink6.led4	gpio_output	high
KIT_A2G_TC334_LITE	TC334	X2	36	P33.8	64	blink6.led5	gpio_output	high
KIT_A2G_TC334_LITE	TC334	X2	38	P33.10	66	blink6.led6	gpio_output	high
KIT_A2G_TC334_LITE	TC334	X2	40	GND		gnd	ground	
KIT_A2G_TC375_LITE	TC375	X2	28	P33.0	70	blink6.led1	gpio_output	high
KIT_A2G_TC375_LITE	TC375	X2	30	P33.2	72	blink6.led2	gpio_output	high
KIT_A2G_TC375_LITE	TC375	X2	32	P33.4	74	blink6.led3	gpio_output	high
KIT_A2G_TC375_LITE	TC375	X2	34	P33.6	76	blink6.led4	gpio_output	high
KIT_A2G_TC375_LITE	TC375	X2	36	P33.8	78	blink6.led5	gpio_output	high
KIT_A2G_TC375_LITE	TC375	X2	38	P33.10	80	blink6.led6	gpio_output	high
KIT_A2G_TC375_LITE	TC375	X2	40	GND		gnd	ground	
```

For P33.8, connect the Shield2Go slot 1 RXD alias to the same electrical net, not to an independent virtual GPIO. The harness is external to the base board and may be enabled/disabled as a separate model component.

### 7.2 Peripheral-model contract

- Resolve CPU writes through the TC3xx PORT33 MMIO peripheral model. Decode the actual SFR addresses from the selected device's authoritative register definitions; never hard-code addresses guessed from another MCU.
- Implement GPIO output latches (`OUT`), output modification (`OMR`), direction and mux (`IOCR0/4/8` for these pins), pad configuration (`PDR0/1`), and sampled pad inputs (`IN`). Treat the output latch and the physical pad as distinct state.
- OMR low-half set bits and high-half clear bits update the corresponding OUT latch bits. A pattern write uses disjoint set and clear masks and must leave all unselected port bits untouched. Implement overlapping-bit behavior according to the reference manual if needed for other software.
- Resolve general-purpose push-pull mode to low/high electrical drive; input/high impedance or reset mode must not be represented as a guaranteed driven low. Honor the device reset state, any pull configuration, alternate-function ownership and pad driver state.
- Timestamp all changed pads from one OMR transaction at the same simulated time, except if a separately configured electrical propagation model introduces delay. Emit events only for actual resolved pad changes. Do not fabricate intermediate binary states when more than one bit changes.
- Model STM progression at the configured clock rate so that the wait function progresses in simulated time. Host sleep or guest-memory pokes are not substitutes for simulating firmware-visible timer behavior.
- Drive the LED component from its resolved electrical or digital pad net, not from direct observation of the firmware counter. The same ELF can be used for SIL and HIL on the matching board.

### 7.3 Electrical model (optional SPICE coupling)

For each of the six branches instantiate one series resistor (470 Ω) and one LED diode with its cathode connected to the common board ground. Connect its anode through the resistor to the pad named in the manifest. The MCU output model supplies 0 V or nominal 3.3 V through a finite output impedance when configured as push-pull; high impedance when the digital mode requires it. Actual output impedance, slew rate, diode I-V characteristics and parasitics must come from measured or vendor data if electrical accuracy is required. Do not idealize a driven output and external voltage source into a short. Report LED current and resolved pad voltage; a simplified digital model may report `ON` only for high driven state, `OFF` for low, and `UNKNOWN` for unresolved/floating state. A physical LED is considered illuminated according to its current, not merely the MCU latch.

### 7.4 OMR reference vectors

For counter value `c`, define `S(c) = sum(((c >> i) & 1) << (2*i))` for i=0..5, `M = 0x0555`, `C(c) = M & ~S(c)`, and `OMR = S(c) | (C(c) << 16)`.

| Counter | Set mask | Clear mask | OMR value |
|---|---|---|---|
| 0x00 | 0x0000 | 0x0555 | 0x05550000 |
| 0x01 | 0x0001 | 0x0554 | 0x05540001 |
| 0x02 | 0x0004 | 0x0551 | 0x05510004 |
| 0x03 | 0x0005 | 0x0550 | 0x05500005 |
| 0x15 | 0x0111 | 0x0444 | 0x04440111 |
| 0x2A | 0x0444 | 0x0111 | 0x01110444 |
| 0x3F | 0x0555 | 0x0000 | 0x00000555 |

Validate all 64 patterns, including the wrap transition. For example, the 0x1F to 0x20 transition clears LED1–5 and sets LED6 at a single modeled OMR transaction.

## 8. Verification and acceptance

| ID | Requirement | Acceptance factor |
|---|---|---|
| BL6-HW-001 | One identical harness shall fit both boards. | Verify X2.28/30/32/34/36/38/40 against the PCB revision and continuity. |
| BL6-HW-002 | Each output shall have independent current limiting. | Inspect six resistor branches and common ground; measured current stays within device limits. |
| BL6-FW-001 | CPU0 shall own all six pins. | Confirm general-purpose push-pull configuration and no competing peripheral/core ownership. |
| BL6-FW-002 | Outputs shall initialize to off. | All six pads are driven low after initialization; no high pulse introduced by output enable. Reset interval may be high impedance. |
| BL6-FW-003 | Counter shall traverse all six-bit states in order. | Decode the pad trace from 0 through 63 and back to 0, with no missing or extra states. |
| BL6-FW-004 | Pattern writes shall be masked and atomic at the port register. | Observe one OMR write per state update, no OUT read-modify-write and no changes to unselected P33 bits. |
| BL6-FW-005 | Nominal delay shall be 500 ms. | With correct clocks and no debugger halts, step interval within proposed ±1% for the standard lab test. Record clock/timer configuration and revise tolerance if needed. |
| BL6-SIL-001 | Package-specific pins shall resolve to identical logical LED nets. | All 12 pad-to-package mappings and both ground connections match section 2. |
| BL6-SIL-002 | Simultaneous pad updates shall share a transaction timestamp. | Exercise carry transitions; no artificial intermediate binary patterns at the digital pad boundary. |
| BL6-SIL-003 | Firmware shall drive the external electrical model through pins. | No counter injection or guest-memory manipulation; capture state from resolved pad nets. |
| BL6-BLD-001 | Builds shall identify device and toolchain. | Archive compiler version, source revisions, flags, linker script hash, ELF, HEX, map and disassembly per board. |
| BL6-BLD-002 | GCC and LLVM builds shall be functionally equivalent. | Once LLVM supports this target, both ELF images pass the same per-board pad-level oracle. |
| BL6-HIL-001 | Hardware shall match the digital SIL pattern. | Capture all six channels for at least 65 seconds at 1 ksample/s or faster; compare decoded stable states and nominal timing. |

For the full waveform test, define time zero as the first stable driven 0x00 state after initialization. At exactly a transition, compare using the captured event timestamp, not an arbitrary host sampling instant. Use a faster capture rate if measuring sub-millisecond skew or electrical transients. The 65-second capture covers at least two nominal 32-second cycles.

### 8.1 Minimal digital oracle

```python
# values sampled once per stable counter state, ordered LED1 -> LED6
# each row is a sequence of six resolved 0/1 samples

def decode(row):
    assert len(row) == 6 and all(v in (0, 1) for v in row)
    return sum(v << i for i, v in enumerate(row))

# rows begins with initial stable zero and includes two complete wraps.
def verify(rows):
    assert len(rows) >= 129
    for n, row in enumerate(rows):
        assert decode(row) == (n & 0x3f), (n, row)
```

Use event grouping by OMR transaction in SIL and settled sampling windows in HIL. Reject X/Z in the stable interval. In electrical simulations, preserve raw voltage and current traces as well as the thresholded digital trace.

## 9. References

1. Infineon, [AURIX TCxx4 Lite Kit user manual, V1.1, 2021-09-21](https://www.infineon.com/assets/row/public/documents/10/44/infineon-aurix-tc334-lite-kit-usermanual-en.pdf). Figure 5, p. 15; Figure 11, p. 23 (U6O, Port 33).
2. Infineon, [AURIX Lite Kit V2 user manual, V2.2, 2022-04-14](https://www.infineon.com/assets/row/public/documents/10/44/infineon-aurix-tc375-lite-kit-usermanual-en.pdf). Figure 5, p. 16; Figure 11, p. 23 (U6O, Port 33).
3. Infineon, [TC3xx architecture and peripheral manual index](https://documentation.infineon.com/aurixtc3xx/docs/qmd1702366622648). Consult the PORT and STM chapters and the appropriate derivative appendix.
4. Infineon, [TC33x/TC32x device appendix](https://www.infineon.com/assets/row/public/documents/10/44/infineon-tc33x-tc32x-aa-step-usermanual-en.pdf).
5. Infineon, [TC37x device appendix](https://www.infineon.com/assets/row/public/documents/10/44/infineon-aurix-tc37x-usermanual-en.pdf).
6. Infineon, [TC3xx datasheet index](https://documentation.infineon.com/aurixtc3xx/docs/nho1702366509393), for pad and package electrical limits.
7. Infineon, [iLLD TC3xx PORT usage](https://infineon.github.io/illd_release_tc3x/latest/group___ifx_lld___port___io___usage.html), for GPIO and pad configuration APIs.
8. Infineon, [AURIX code examples](https://github.com/Infineon/AURIX_code_examples) and [TC3xx iLLD release](https://github.com/Infineon/illd_release_tc3x).
9. NoMore201, [GNU TriCore toolchain](https://github.com/NoMore201/tricore-gcc-toolchain) and [TC334 CMake sample](https://github.com/NoMore201/aurix-cmake-code-sample), including its README and CMakePresets.json.

## 10. Status and limitations

- Connector assignments and U6 package pins were cross-checked against the two official board manual figures and schematic text. Match the purchased hardware revision before assembly.
- The six-GPIO mapping is verified; individual alternate-function PWM routes have not been verified and are outside this example.
- The application implementation and test contract are provided, but neither firmware nor harness has been built or executed in this environment. The TC334 GNU build route is based on the upstream documented commands; TC375 GNU adaptation and fully native LLVM builds remain integration tasks. Flashing on Linux is unverified.
- The counter timing, active-high wiring, nominal resistor value and test tolerances are chosen design defaults. They are not vendor-certified operating limits or functional-safety qualification evidence.
- Retain and review applicable licenses for the vendor example, iLLD, compiler and runtime components when distributing derivative projects.
