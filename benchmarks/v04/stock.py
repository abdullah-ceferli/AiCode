def stock(d,sold):
 r=d.copy()
 for k in sold:r[k]=r.get(k,0)-1
 return r
