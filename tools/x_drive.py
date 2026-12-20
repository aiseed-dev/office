"""XTEST driver: real pointer and keys on a nested display.
usage: xd.py DISPLAY cmd args...
 click X Y [shift] | dclick X Y | drag X0 Y0 X1 Y1 [shift] | key NAME[+mod...] | type TEXT | wheel X Y N (N<0 up)
"""
import ctypes, sys, time
x11 = ctypes.CDLL("libX11.so.6"); xt = ctypes.CDLL("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p; x11.XOpenDisplay.argtypes=[ctypes.c_char_p]
x11.XStringToKeysym.restype = ctypes.c_ulong; x11.XStringToKeysym.argtypes=[ctypes.c_char_p]
xt.XTestFakeMotionEvent.argtypes=[ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]
xt.XTestFakeButtonEvent.argtypes=[ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
xt.XTestFakeKeyEvent.argtypes=[ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
x11.XKeysymToKeycode.restype=ctypes.c_ubyte; x11.XKeysymToKeycode.argtypes=[ctypes.c_void_p, ctypes.c_ulong]
d = x11.XOpenDisplay(sys.argv[1].encode())
def fl(t=0.15): x11.XFlush(d); time.sleep(t)
def move(x,y): xt.XTestFakeMotionEvent(d,-1,x,y,0); fl(0.12)
def kc(name): return x11.XKeysymToKeycode(d, x11.XStringToKeysym(name.encode()))
def mods(ms, down):
    for m in ms: xt.XTestFakeKeyEvent(d, kc({'shift':'Shift_L','ctrl':'Control_L','alt':'Alt_L'}[m]), 1 if down else 0, 0)
    fl(0.05)
def btn(n, down): xt.XTestFakeButtonEvent(d, n, 1 if down else 0, 0); fl(0.06)
def click(x,y,ms=()):
    move(x,y); mods(ms,True); btn(1,True); btn(1,False); mods(ms,False); fl(0.3)
def key(spec):
    parts=spec.split('+'); ms=[p for p in parts[:-1]]; k=parts[-1]
    mods(ms,True); c=kc(k)
    xt.XTestFakeKeyEvent(d,c,1,0); fl(0.04); xt.XTestFakeKeyEvent(d,c,0,0); fl(0.04); mods(ms,False); fl(0.25)
a=sys.argv[2:]
if a[0]=='click': click(int(a[1]),int(a[2]),a[3:])
elif a[0]=='dclick':
    move(int(a[1]),int(a[2]))
    for _ in range(2): xt.XTestFakeButtonEvent(d,1,1,0); x11.XFlush(d); time.sleep(0.03); xt.XTestFakeButtonEvent(d,1,0,0); x11.XFlush(d); time.sleep(0.05)
    fl(0.3)
elif a[0]=='rclick':
    move(int(a[1]),int(a[2])); xt.XTestFakeButtonEvent(d,3,1,0); x11.XFlush(d); time.sleep(0.05); xt.XTestFakeButtonEvent(d,3,0,0); fl(0.4)
elif a[0]=='tclick':
    move(int(a[1]),int(a[2]))
    for _ in range(3): xt.XTestFakeButtonEvent(d,1,1,0); x11.XFlush(d); time.sleep(0.03); xt.XTestFakeButtonEvent(d,1,0,0); x11.XFlush(d); time.sleep(0.05)
    fl(0.3)
elif a[0]=='drag':
    x0,y0,x1,y1=map(int,a[1:5]); ms=a[5:]
    move(x0,y0); mods(ms,True); btn(1,True); fl(0.2)
    for i in range(1,13): move(x0+(x1-x0)*i//12, y0+(y1-y0)*i//12)
    btn(1,False); mods(ms,False); fl(0.3)
elif a[0]=='key':
    for s in a[1:]: key(s)
elif a[0]=='type':
    names={' ':'space','(':'parenleft',')':'parenright',':':'colon','=':'equal','#':'numbersign','\'':'apostrophe','"':'quotedbl','_':'underscore','.':'period',',':'comma','+':'plus','-':'minus','[':'bracketleft',']':'bracketright','/':'slash','@':'at','0':'0'}
    for ch in a[1]:
        if ch=='\n': key('Return'); continue
        up = ch.isupper() or ch in ':()"_+#@'
        nm=names.get(ch,ch)
        key(('shift+' if up else '')+nm)
elif a[0]=='wheel':
    x,y,n=int(a[1]),int(a[2]),int(a[3]); move(x,y)
    for _ in range(abs(n)): btn(4 if n<0 else 5, True); btn(4 if n<0 else 5, False)
    fl(0.3)
elif a[0]=='move': move(int(a[1]),int(a[2]))
