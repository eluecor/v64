set -e
# Sin SMM: v64 no emula el modo de gestion del sistema; con SMM y el PM de PIIX4 (acpi: true)
# SeaBIOS esperaba una SMI que nunca llegaba y el arranque acababa en triple fallo.
git clone https://github.com/coreboot/seabios.git || true
(cd seabios && git checkout rel-1.16.2)

cp seabios.config seabios/.config
make -C seabios
cp seabios/out/bios.bin seabios.bin
cp seabios/out/vgabios.bin vgabios.bin

cp seabios-debug.config seabios/.config
make -C seabios
cp seabios/out/bios.bin seabios-debug.bin
cp seabios/out/vgabios.bin vgabios-debug.bin
