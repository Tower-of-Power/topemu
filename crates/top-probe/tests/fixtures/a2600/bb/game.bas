 rem TopEmu debugger fixture, batari Basic. Original program for this repository.
 rem A square that moves with the joystick. Two banks are not needed: the
 rem point is that the labels and statement lines survive into the DASM output.
 player0:
 %00111100
 %01111110
 %01111110
 %00111100
end
 COLUBK = $0E
 COLUP0 = $44
 x = 80 : y = 40
mainloop
 player0x = x : player0y = y
 if joy0left then x = x - 1
 if joy0right then x = x + 1
 gosub moveup
 drawscreen
 goto mainloop
moveup
 if joy0up then y = y - 1
 return
