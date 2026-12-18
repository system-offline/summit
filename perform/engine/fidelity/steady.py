"""Steady-speed spur table (FIDELITY.md section 3). Usage: python -I steady.py DIR, where DIR/<rate>/{legacy,new}/master.wav
are renders of a 220 Hz saw at rates 0.92/1.08/1.5/2.0 (pitch_range + pitch, see FIDELITY.md)."""
import sys, numpy as np, soundfile as sf
F=sys.argv[1]
for r in ["0.92","1.08","1.5","2.0"]:
    row=[]
    for m in ["legacy","new"]:
        x,sr=sf.read(f"{F}/{r}/{m}/master.wav"); x=x[:,0][sr:3*sr-1]
        w=np.blackman(len(x)); X=np.abs(np.fft.rfft(x*w))**2; f=np.fft.rfftfreq(len(x),1/sr)
        f0=220*float(r); h=np.round(f/f0); harm=(np.abs(f-h*f0)<8)&(h>=1)
        audible=f<16000
        sig=X[harm].sum(); spur=X[~harm & audible & (f>20)].sum()
        row.append(10*np.log10(spur/sig))
    print(f"rate {r}: spurious (non-harmonic, <16 kHz) re signal: Hermite {row[0]:6.1f} dB, sinc {row[1]:6.1f} dB")
