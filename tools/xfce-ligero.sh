#!/bin/sh
# Aligera Xfce para usarlo dentro de v64 (la CPU emulada es el recurso escaso).
# Ejecutar DENTRO del sistema invitado, con el usuario del escritorio y sin Xfce abierto:
#     sh xfce-ligero.sh
# Guarda la configuracion anterior en ~/.config/xfce4.antes. Para volver atras:
#     rm -rf ~/.config/xfce4 && mv ~/.config/xfce4.antes ~/.config/xfce4
set -e
C="${HOME:?}/.config"
[ -d "$C/xfce4" ] && [ ! -e "$C/xfce4.antes" ] && cp -a "$C/xfce4" "$C/xfce4.antes"
D="$C/xfce4/xfconf/xfce-perchannel-xml"
mkdir -p "$D" "$C/autostart"
H='<?xml version="1.0" encoding="UTF-8"?>'

# Ventanas: sin composicion (sombras y transparencias por CPU); mover y redimensionar solo el marco
cat > "$D/xfwm4.xml" <<X
$H
<channel name="xfwm4" version="1.0">
  <property name="general" type="empty">
    <property name="use_compositing" type="bool" value="false"/>
    <property name="theme" type="string" value="Default"/>
    <property name="box_move" type="bool" value="true"/>
    <property name="box_resize" type="bool" value="true"/>
    <property name="workspace_count" type="int" value="1"/>
  </property>
</channel>
X

# Tema incorporado en GTK (no hay que interpretar miles de lineas de CSS), sin animaciones
cat > "$D/xsettings.xml" <<X
$H
<channel name="xsettings" version="1.0">
  <property name="Net" type="empty">
    <property name="ThemeName" type="string" value="Adwaita"/>
    <property name="IconThemeName" type="string" value="Adwaita"/>
    <property name="EnableEventSounds" type="bool" value="false"/>
    <property name="EnableInputFeedbackSounds" type="bool" value="false"/>
  </property>
  <property name="Gtk" type="empty">
    <property name="EnableAnimations" type="bool" value="false"/>
    <property name="MenuImages" type="bool" value="false"/>
    <property name="ButtonImages" type="bool" value="false"/>
  </property>
</channel>
X

# Un solo panel: menu, tareas y reloj
cat > "$D/xfce4-panel.xml" <<X
$H
<channel name="xfce4-panel" version="1.0">
  <property name="configver" type="int" value="2"/>
  <property name="panels" type="array">
    <value type="int" value="1"/>
    <property name="panel-1" type="empty">
      <property name="position" type="string" value="p=6;x=0;y=0"/>
      <property name="length" type="uint" value="100"/>
      <property name="position-locked" type="bool" value="true"/>
      <property name="size" type="uint" value="26"/>
      <property name="plugin-ids" type="array">
        <value type="int" value="1"/>
        <value type="int" value="2"/>
        <value type="int" value="3"/>
        <value type="int" value="4"/>
      </property>
    </property>
  </property>
  <property name="plugins" type="empty">
    <property name="plugin-1" type="string" value="applicationsmenu"/>
    <property name="plugin-2" type="string" value="tasklist"/>
    <property name="plugin-3" type="string" value="separator">
      <property name="expand" type="bool" value="true"/>
      <property name="style" type="uint" value="0"/>
    </property>
    <property name="plugin-4" type="string" value="clock"/>
  </property>
</channel>
X

# Escritorio de color liso, sin imagen de fondo ni iconos
{
echo "$H"
echo '<channel name="xfce4-desktop" version="1.0">'
echo '  <property name="backdrop" type="empty"><property name="screen0" type="empty">'
for m in monitor0 monitorscreen monitordefault monitorVirtual1 monitorVGA-1; do
echo "    <property name=\"$m\" type=\"empty\"><property name=\"workspace0\" type=\"empty\">"
echo '      <property name="image-style" type="int" value="0"/>'
echo '      <property name="color-style" type="int" value="0"/>'
echo '      <property name="rgba1" type="array"><value type="double" value="0.16"/><value type="double" value="0.27"/><value type="double" value="0.42"/><value type="double" value="1"/></property>'
echo '    </property></property>'
done
echo '  </property></property>'
echo '  <property name="desktop-icons" type="empty"><property name="style" type="int" value="0"/></property>'
echo '</channel>'
} > "$D/xfce4-desktop.xml"

# Sesion: sin Thunar residente (se abre igual al usarlo) ni pantalla de presentacion
cat > "$D/xfce4-session.xml" <<X
$H
<channel name="xfce4-session" version="1.0">
  <property name="general" type="empty">
    <property name="FailsafeSessionName" type="string" value="Failsafe"/>
    <property name="SaveOnExit" type="bool" value="false"/>
  </property>
  <property name="sessions" type="empty">
    <property name="Failsafe" type="empty">
      <property name="IsFailsafe" type="bool" value="true"/>
      <property name="Count" type="int" value="4"/>
      <property name="Client0_Command" type="array"><value type="string" value="xfwm4"/></property>
      <property name="Client0_Priority" type="int" value="15"/>
      <property name="Client1_Command" type="array"><value type="string" value="xfsettingsd"/></property>
      <property name="Client1_Priority" type="int" value="20"/>
      <property name="Client2_Command" type="array"><value type="string" value="xfce4-panel"/></property>
      <property name="Client2_Priority" type="int" value="25"/>
      <property name="Client3_Command" type="array"><value type="string" value="xfdesktop"/></property>
      <property name="Client3_Priority" type="int" value="35"/>
    </property>
  </property>
</channel>
X

# Sin salvapantallas: dibujar en reposo gasta CPU
printf '[Desktop Entry]\nType=Application\nName=xscreensaver\nHidden=true\n' > "$C/autostart/xscreensaver.desktop"
echo "Xfce aligerado. Cierra la sesion y vuelve a entrar para aplicarlo."
