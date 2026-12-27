def calibrate(xs,gain,bias):return [min(1.0,max(0.0,x*gain+bias)) for x in xs]
