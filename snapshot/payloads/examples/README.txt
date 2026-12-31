Run greeting, lanterns or controls in Terminal for a quick demonstration.

Open Terminal and build the examples in your home directory.

cd ~
cp /usr/share/examples/lanterns.c .
cp /usr/share/examples/form.c .
clang -g -O0 lanterns.c /lib/libgultall_ui.so.1 -o lanterns
clang -g -O0 form.c /lib/libgultall_ui.so.1 -o greeting
./greeting

Type a name. Tab to the checkbox, press Space, then Tab and Enter.
Drag the window corner. Show stays at the lower right. Alt+F4 closes it.

./lanterns

Each press switches a lantern and its immediate horizontal and vertical
neighbors. Turn them all off. Click or use Tab, Shift+Tab and Space.
Restart resets the puzzle. Press Alt+A to open the application menu.

Build controls.c in the same way to try tabs, list, combo, radio and slider input.

The controls example calls gultall_ui_v1_run_menus. Press Alt+V to open
View. Ctrl+D toggles the independent checkmark and Ctrl+U selects Summer
under Season even when the menu is closed. Reopen View to see both states.
The first menu descriptor supplies application commands. The toolkit adds
About and Exit. Set PUI_NO_ABOUT in the config flags to omit About.
