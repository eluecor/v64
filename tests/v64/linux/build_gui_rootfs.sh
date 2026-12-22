#!/bin/bash
# Construye build/initrd-gui.gz: busybox + Xorg (fbdev/evdev) + twm + xterm + x11-apps,
# copiando binarios, modulos y bibliotecas desde un sistema Ubuntu x86-64 con estos paquetes:
#   xserver-xorg-core xserver-xorg-video-fbdev xserver-xorg-input-evdev xinit twm xterm
#   x11-apps xfonts-base x11-xkb-utils xkb-data busybox-static
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../.." && pwd)
R=${WORK:-/tmp/v64-gui-rootfs}
rm -rf "$R" && mkdir -p "$R"
mkdir -p "$R"/{bin,sbin,proc,sys,dev,etc,tmp,root,var/lib/xkb,var/log,run,usr/bin,usr/sbin,etc/X11}
chmod 1777 "$R/tmp"

BB=$(command -v busybox || true)
if [ -z "$BB" ] || ! file "$BB" | grep -q static; then
    BB=/tmp/v64-busybox/usr/bin/busybox
    if [ ! -x "$BB" ]; then
        mkdir -p /tmp/v64-busybox && (cd /tmp/v64-busybox && apt-get download busybox-static && dpkg-deb -x busybox-static_*.deb .)
    fi
fi
cp "$BB" "$R/bin/busybox"

# Ubuntu usa /usr fusionado: /lib -> usr/lib, /lib64 -> usr/lib64, /sbin -> usr/sbin.
mkdir -p "$R/usr/lib" "$R/usr/lib64"
ln -s usr/lib "$R/lib"
ln -s usr/lib64 "$R/lib64"
copy() {  # copia un fichero en su ruta canonica (directorio resuelto), conservando enlaces
    for f in "$@"; do
        [ -e "$f" ] || continue
        local d; d=$(readlink -f "$(dirname "$f")")
        mkdir -p "$R$d"
        [ -e "$R$d/$(basename "$f")" ] || cp -a "$f" "$R$d/"
        if [ -L "$f" ]; then  # seguir la cadena de enlaces paso a paso (enlaces intermedios incluidos)
            local t; t=$(readlink "$f")
            case "$t" in /*) ;; *) t="$(dirname "$f")/$t" ;; esac
            copy "$t"
        fi
    done
}
copy_libs() {  # copia las bibliotecas compartidas de los ficheros ELF indicados
    for f in "$@"; do
        ldd "$f" 2>/dev/null | grep -o '/[^ ]*' | while read -r l; do copy "$l"; done
    done
}

BINS="/usr/lib/xorg/Xorg /usr/bin/xkbcomp /usr/bin/twm /usr/bin/xterm /usr/bin/xclock /usr/bin/xeyes \
      /usr/bin/xsetroot /usr/bin/xlogo /usr/bin/xdpyinfo"
copy $BINS
copy_libs $BINS
copy /lib64/ld-linux-x86-64.so.2
MODS=$(find /usr/lib/xorg/modules -name '*.so')
copy $MODS
copy_libs $MODS
mkdir -p "$R/usr/share"
cp -a /usr/share/X11 "$R/usr/share/"
mkdir -p "$R/usr/share/fonts/X11"
cp -a /usr/share/fonts/X11/misc "$R/usr/share/fonts/X11/"
copy /etc/X11/twm/system.twmrc /usr/share/X11/twm/system.twmrc

cat > "$R/etc/X11/xorg.conf" <<'EOF'
Section "ServerFlags"
    Option "AutoAddDevices" "false"
    Option "AutoEnableDevices" "false"
    Option "DontVTSwitch" "true"
EndSection
Section "Files"
    FontPath "/usr/share/fonts/X11/misc"
    ModulePath "/usr/lib/xorg/modules"
    XkbDir "/usr/share/X11/xkb"
EndSection
Section "Device"
    Identifier "fb"
    Driver "fbdev"
    Option "fbdev" "/dev/fb0"
EndSection
Section "InputDevice"
    Identifier "kbd"
    Driver "evdev"
    Option "Device" "/dev/input/event0"
EndSection
Section "InputDevice"
    Identifier "mouse"
    Driver "evdev"
    Option "Device" "/dev/input/event1"
EndSection
Section "ServerLayout"
    Identifier "v64"
    Screen "screen"
    InputDevice "kbd" "CoreKeyboard"
    InputDevice "mouse" "CorePointer"
EndSection
Section "Screen"
    Identifier "screen"
    Device "fb"
EndSection
EOF

cat > "$R/init" <<'EOF'
#!/bin/busybox sh
/bin/busybox mount -t proc proc /proc
/bin/busybox mount -t sysfs sys /sys
/bin/busybox mount -t devtmpfs dev /dev 2>/dev/null
/bin/busybox mkdir -p /usr/bin /usr/sbin /dev/pts /tmp/.X11-unix
/bin/busybox mount -t devpts devpts /dev/pts
/bin/busybox mount -t tmpfs tmpfs /tmp && /bin/busybox mkdir -p /tmp/.X11-unix
/bin/busybox --install -s
export PATH=/usr/bin:/bin:/sbin:/usr/sbin HOME=/root LANG=C LD_LIBRARY_PATH=/usr/local/lib
echo "V64-LINUX-USERSPACE-OK $(uname -m)"
ls /dev/fb* /dev/input/ 2>&1
if grep -q ' gui' /proc/cmdline; then
    echo "V64-GUI: arrancando Xorg"
    /usr/lib/xorg/Xorg :0 -config /etc/X11/xorg.conf -logfile /tmp/Xorg.log -nolisten tcp -novtswitch vt1 &
    for i in $(seq 1 600); do [ -e /tmp/.X11-unix/X0 ] && break; sleep 1; done
    echo "V64-GUI: Xorg listo"
    export DISPLAY=:0
    xsetroot -solid '#2b4f6e'
    twm &
    xclock -geometry 200x200+20+20 &
    xeyes -geometry 200x120+240+20 &
    xterm -geometry 80x24+20+260 -e sh -c 'echo "Linux x86-64 en v64"; uname -a; cat /proc/cpuinfo | head -5; exec sh' &
    xlogo -geometry 150x150+500+20 &
    echo "V64-GUI: escritorio lanzado"
fi
exec /bin/busybox setsid /bin/busybox cttyhack /bin/busybox sh
EOF
chmod +x "$R/init"
(cd "$R" && find . | cpio -o -H newc 2>/dev/null | gzip -6) > "$ROOT/build/initrd-gui.gz"
du -sh "$R" "$ROOT/build/initrd-gui.gz"
