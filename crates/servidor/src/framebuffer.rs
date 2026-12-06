//! Framebuffer compartido entre la fuente (escribe) y el encoder (lee).

/// Imagen BGRX de 32 bits por píxel, filas contiguas sin relleno.
pub struct Framebuffer {
    pub ancho: u16,
    pub alto: u16,
    pub datos: Vec<u8>,
}

impl Framebuffer {
    pub fn nuevo(ancho: u16, alto: u16) -> Self {
        Self {
            ancho,
            alto,
            datos: vec![0; ancho as usize * alto as usize * 4],
        }
    }

    pub fn redimensionar(&mut self, ancho: u16, alto: u16) {
        self.ancho = ancho;
        self.alto = alto;
        self.datos = vec![0; ancho as usize * alto as usize * 4];
    }

    /// Copia una región de píxeles BGRX. Falla si la región se sale de la imagen.
    pub fn aplicar_region(
        &mut self,
        x: u16,
        y: u16,
        ancho: u16,
        alto: u16,
        pixeles: &[u8],
    ) -> Result<(), String> {
        let (x, y, w, h) = (x as usize, y as usize, ancho as usize, alto as usize);
        let (fw, fh) = (self.ancho as usize, self.alto as usize);
        if x + w > fw || y + h > fh {
            return Err(format!("región {w}x{h} en ({x},{y}) fuera de {fw}x{fh}"));
        }
        if pixeles.len() != w * h * 4 {
            return Err(format!(
                "se esperaban {} bytes, llegaron {}",
                w * h * 4,
                pixeles.len()
            ));
        }
        for fila in 0..h {
            let origen = &pixeles[fila * w * 4..(fila + 1) * w * 4];
            let inicio = ((y + fila) * fw + x) * 4;
            self.datos[inicio..inicio + w * 4].copy_from_slice(origen);
        }
        Ok(())
    }

    /// Copia un rectángulo dentro de la propia imagen (encoding CopyRect).
    pub fn copiar_region(
        &mut self,
        origen_x: u16,
        origen_y: u16,
        x: u16,
        y: u16,
        ancho: u16,
        alto: u16,
    ) -> Result<(), String> {
        let (fw, fh) = (self.ancho as usize, self.alto as usize);
        let (sx, sy, dx, dy, w, h) = (
            origen_x as usize,
            origen_y as usize,
            x as usize,
            y as usize,
            ancho as usize,
            alto as usize,
        );
        if sx + w > fw || sy + h > fh || dx + w > fw || dy + h > fh {
            return Err("CopyRect fuera de la imagen".into());
        }
        // Orden de filas según la dirección para no pisar datos aún no copiados.
        let filas: Box<dyn Iterator<Item = usize>> = if dy > sy {
            Box::new((0..h).rev())
        } else {
            Box::new(0..h)
        };
        for fila in filas {
            let o = ((sy + fila) * fw + sx) * 4;
            let d = ((dy + fila) * fw + dx) * 4;
            self.datos.copy_within(o..o + w * 4, d);
        }
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn aplica_region_y_valida_limites() {
        let mut fb = Framebuffer::nuevo(4, 3);
        fb.aplicar_region(1, 1, 2, 1, &[1, 2, 3, 4, 5, 6, 7, 8])
            .unwrap();
        assert_eq!(
            &fb.datos[(4 + 1) * 4..(4 + 3) * 4],
            &[1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert!(fb.aplicar_region(3, 0, 2, 1, &[0; 8]).is_err());
        assert!(fb.aplicar_region(0, 2, 1, 2, &[0; 8]).is_err());
        assert!(fb.aplicar_region(0, 0, 1, 1, &[0; 3]).is_err());
    }

    #[test]
    fn copia_region_superpuesta() {
        let mut fb = Framebuffer::nuevo(1, 3);
        fb.aplicar_region(0, 0, 1, 3, &[1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3])
            .unwrap();
        fb.copiar_region(0, 0, 0, 1, 1, 2).unwrap();
        assert_eq!(fb.datos, vec![1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2]);
    }
}
