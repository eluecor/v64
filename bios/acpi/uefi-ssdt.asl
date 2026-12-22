// SSDT para UEFI: completa la DSDT de SeaBIOS (lo que SeaBIOS genera al arrancar).
// Los valores 0x8A7A6A5x los sustituye src/uefi.js.
DefinitionBlock ("ssdt.aml", "SSDT", 1, "V64   ", "V64SSDT ", 1)
{
    External (\_SB.PCI0, DeviceObj)
    Name (\P0S, 0x8A7A6A51)   // ventana PCI de 32 bits
    Name (\P0E, 0x8A7A6A52)
    Name (\P1V, 0)
    Name (\P1S, Buffer (8) {})
    Name (\P1E, Buffer (8) {})
    Name (\P1L, Buffer (8) {})
    Name (\CPUS, 0x8A7A6A53)  // mapa de bits de CPU
    Name (\_S5, Package (4) { 0, 0, 0, 0 })
    Scope (\_SB)
    {
        Processor (CP00, 0, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 1)) { Return (0x0F) } Return (0) }
        }
        Processor (CP01, 1, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 2)) { Return (0x0F) } Return (0) }
        }
        Processor (CP02, 2, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 4)) { Return (0x0F) } Return (0) }
        }
        Processor (CP03, 3, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 8)) { Return (0x0F) } Return (0) }
        }
        Processor (CP04, 4, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 16)) { Return (0x0F) } Return (0) }
        }
        Processor (CP05, 5, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 32)) { Return (0x0F) } Return (0) }
        }
        Processor (CP06, 6, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 64)) { Return (0x0F) } Return (0) }
        }
        Processor (CP07, 7, 0x0000B010, 0x06) {
            Method (_STA, 0) { If (And (CPUS, 128)) { Return (0x0F) } Return (0) }
        }
        Method (NTFY, 2) {}
        Name (CPON, Package (1) { 1 })
        Scope (PCI0) { Method (PCNT, 2) {} }
    }
}
