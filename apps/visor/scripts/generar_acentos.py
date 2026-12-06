"""Genera src/compartido/estilos/acentos.css y verifica el contraste AA de cada acento.

Uso (desde apps/visor): python scripts/generar_acentos.py --css src/compartido/estilos/acentos.css
Sin --css solo imprime los contrastes. Sale con código 1 si algún par queda bajo 4,5:1.
"""
import sys
# nombre: (claro: primario, hover, contraste, suave), (oscuro: primario, hover, contraste, suave)
P = {
 "azul":    (("#1d5fd1","#184fae","#ffffff","#edf3fd"), ("#6ea8ff","#94bfff","#06162e","#11213b")),
 "violeta": (("#6a3fd4","#5833b4","#ffffff","#f3effd"), ("#a98cfa","#c2affc","#170c33","#211a3d")),
 "dorado":  (("#6b5a12","#56480e","#ffffff","#f6f2e0"), ("#d8c06e","#e6d394","#201a03","#2a2716")),
 "naranja": (("#ad4a0c","#913e0a","#ffffff","#fcf0e7"), ("#fb9a3c","#fcb46d","#2a1302","#35220f")),
 "rosa":    (("#bb2469","#9f1e59","#ffffff","#fcedf4"), ("#f472b6","#f799cb","#2e0a1c","#381528")),
 "coral":   (("#b53f2a","#993523","#ffffff","#fcefeb"), ("#ff8a6b","#ffa78f","#2e0f06","#3a1b13")),
 "grafito": (("#2c3a42","#1b252b","#ffffff","#e8eef0"), ("#d3dce0","#f2f6f7","#0b1014","#1e272e")),
}
def l(h):
    c=[int(h[i:i+2],16)/255 for i in (1,3,5)]
    c=[v/12.92 if v<=0.03928 else ((v+0.055)/1.055)**2.4 for v in c]
    return 0.2126*c[0]+0.7152*c[1]+0.0722*c[2]
def r(a,b):
    x,y=sorted([l(a),l(b)],reverse=True); return (x+0.05)/(y+0.05)
falla=False
for n,(cl,os_) in P.items():
    pc=[("btn",cl[2],cl[0]),("btn-hover",cl[2],cl[1]),("txt/fondo",cl[0],"#f4f7f8"),("txt/sup",cl[0],"#ffffff"),("txt/suave",cl[0],cl[3])]
    po=[("btn",os_[2],os_[0]),("btn-hover",os_[2],os_[1]),("txt/fondo",os_[0],"#0b1014"),("txt/sup",os_[0],"#11181d"),("txt/sup2",os_[0],"#182128"),("txt/suave",os_[0],os_[3])]
    linea=[]
    for t,ps in (("claro",pc),("oscuro",po)):
        for k,a,b in ps:
            v=r(a,b); 
            if v<4.5: falla=True
            linea.append(f"{t[0]}:{k}={v:.1f}{'!' if v<4.5 else ''}")
    print(n.ljust(8)," ".join(linea))
if "--css" in sys.argv:
    out=["/* Acentos opcionales (Ajustes → Acento). El verde azulado está en tokens.css.",
         "   Generado y verificado (contraste AA) con apps/visor/scripts/generar_acentos.py. */"]
    def bloque(sel,v):
        return f"{sel} {{\n  --primary: {v[0]};\n  --primary-hover: {v[1]};\n  --primary-contrast: {v[2]};\n  --primary-soft: {v[3]};\n}}"
    # Muestras para el selector de Ajustes: cada acento en el tono del tema vigente.
    muestras={"verde-azulado":("#0a7877","#2dd4c4"),**{n:(cl[0],os_[0]) for n,(cl,os_) in P.items()}}
    NL=chr(10)
    def vars_muestra(i,sangria=""):
        return NL.join(f"{sangria}  --muestra-{n}: {v[i]};" for n,v in muestras.items())
    out.append(":root {"+NL+vars_muestra(0)+NL+"}")
    out.append('@media (prefers-color-scheme: dark) {'+NL+'  :root:not([data-theme="light"]) {'+NL+vars_muestra(1,"  ")+NL+"  }"+NL+"}")
    out.append(':root[data-theme="dark"] {'+NL+vars_muestra(1)+NL+"}")
    for n,(cl,os_) in P.items():
        a=f':root[data-acento="{n}"]'
        out.append(bloque(a,cl))
        out.append("@media (prefers-color-scheme: dark) {\n  "+bloque(f'{a}:not([data-theme="light"])',os_).replace("\n","\n  ")+"\n}")
        out.append(bloque(f'{a}[data-theme="dark"]',os_))
    open(sys.argv[sys.argv.index("--css")+1],"w",encoding="utf-8",newline="\n").write("\n".join(out)+"\n")
sys.exit(1 if falla else 0)
