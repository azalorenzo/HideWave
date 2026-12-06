use eframe::egui::{self, Context, RichText, Ui};
use hidewave::{archive::Quality, messages::Language};

use super::{design::Colors, quality_name};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Guide,
    Questions,
}

impl Section {
    pub fn show(&mut self, ctx: &Context, lang: Language) -> bool {
        let colors = Colors::new(ctx.style().visuals.dark_mode);
        let frame = egui::Frame::popup(&ctx.style())
            .fill(colors.card)
            .stroke(egui::Stroke::new(1.0_f32, colors.border))
            .inner_margin(20)
            .corner_radius(15);
        let available = ctx.content_rect();
        egui::Modal::new(egui::Id::new("help"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width((available.width() - 64.0).min(530.0));
                if let Some(body) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Body) {
                    body.size = 14.0;
                }
                ui.heading(
                    RichText::new(lang.text("Ayuda de HideWave", "HideWave help")).size(24.0),
                );
                ui.horizontal(|ui| {
                    ui.selectable_value(self, Self::Guide, lang.text("Guía de uso", "User guide"));
                    ui.selectable_value(
                        self,
                        Self::Questions,
                        lang.text("Preguntas frecuentes", "FAQ"),
                    );
                });
                ui.separator();

                let section_id = match self {
                    Self::Guide => "guide",
                    Self::Questions => "questions",
                };
                egui::ScrollArea::vertical()
                    .id_salt(section_id)
                    .max_height((available.height() - 180.0).clamp(150.0, 435.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| match self {
                        Self::Guide => guide(ui, lang),
                        Self::Questions => questions(ui, lang),
                    });

                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(lang.text("Cerrar", "Close")).clicked() {
                        ui.close();
                    }
                });
            })
            .should_close()
    }
}

fn guide(ui: &mut Ui, lang: Language) {
    ui.heading(lang.text("Ocultar archivos", "Hide files"));
    steps(ui, &[
        lang.text(
            "Empieza en Ocultar archivos y elige el audio que llevará tus archivos. Puedes buscarlo en el selector o arrastrar un WAV, FLAC, APE o MP3 a la zona de audio.",
            "Start in Hide files and choose the audio that will carry your files. Browse for it or drop a WAV, FLAC, APE or MP3 into the audio area.",
        ),
        lang.text(
            "Agrega los archivos que quieres ocultar y fíjate en cuánto espacio queda en Capacidad. Si la selección no cabe, un audio más largo te dará más margen. También puedes bajar la calidad si te resulta aceptable modificar más el sonido.",
            "Add the files you want to hide and check the remaining space under Capacity. If they do not fit, a longer audio file can give you more room. You can also lower the quality setting if you are comfortable with making larger changes to the sound.",
        ),
        lang.text(
            "Antes de guardar, revisa Seguridad y exportación. Puedes dejar el cifrado AES-256-GCM y la salida FLAC, que vienen seleccionados. Si quieres que la recuperación también exija archivos llave, agrégalos o genéralos aquí.",
            "Before saving, review Security and export. You can keep the default settings, AES-256-GCM encryption and FLAC output. If you also want recovery to require key files, add or generate them here.",
        ),
        lang.text(
            "Cuando esté todo listo, pulsa Guardar audio protegido. HideWave te pedirá que establezcas y confirmes una contraseña de al menos 8 caracteres antes de elegir el destino. Guarda ese audio, ya que lo necesitarás para recuperar los archivos.",
            "When everything is ready, select Save protected audio. HideWave will ask you to set and confirm a password of at least eight characters before you choose where to save. Keep the resulting audio so you can recover the files later.",
        ),
    ]);

    ui.add_space(8.0);
    ui.heading(lang.text("Recuperar archivos", "Recover files"));
    steps(ui, &[
        lang.text(
            "En Recuperar archivos, abre el audio protegido que guardaste. Ese archivo contiene los datos ocultos.",
            "In Recover files, open the protected audio you saved. That file contains the hidden data.",
        ),
        lang.text(
            "Si añadiste archivos llave al proteger el audio, selecciona cada uno de ellos. Puedes usar copias siempre que su contenido sea idéntico.",
            "If you added key files when you protected the audio, select each of them. Copies work as long as their contents are identical.",
        ),
        lang.text(
            "Con Ver archivos puedes consultar el contenido antes de extraerlo. Cuando quieras guardar una copia, pulsa Extraer archivos y elige una carpeta. Introduce la contraseña original cuando HideWave te la pida.",
            "Use View files to check the contents before extracting them. When you want to save a copy, select Extract files and choose a folder. Enter the original password when HideWave prompts you.",
        ),
    ]);
}

fn steps(ui: &mut Ui, steps: &[&str]) {
    let colors = Colors::for_ui(ui);
    for (index, text) in steps.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.colored_label(
                colors.accent,
                RichText::new(format!("{}.", index + 1)).strong(),
            );
            ui.add(egui::Label::new(*text).wrap());
        });
    }
}

fn questions(ui: &mut Ui, lang: Language) {
    let items = [
        (
            "password",
            lang.text("¿Pueden saltarse la contraseña modificando el código?", "Can someone bypass the password by changing the code?"),
            lang.text(
                "El cuadro de contraseña solo recoge lo que escribes. Al proteger un audio, HideWave usa Argon2id para derivar una clave de cifrado a partir de la contraseña, un valor aleatorio guardado en el audio y el contenido de los archivos llave, si los usaste. El audio contiene los nombres y los archivos cifrados. La contraseña y la clave de cifrado quedan fuera del audio.\n\nPor eso, modificar el código para omitir el cuadro o ignorar un mensaje de error no permite obtener la clave correcta. Si la clave es distinta, la verificación criptográfica falla y HideWave no puede devolver los archivos originales. El código fuente muestra cómo se hace esa verificación y cómo se deriva la clave, pero los datos secretos necesarios los pones tú.\n\nArgon2id hace que probar cada contraseña tenga un costo, aunque una contraseña débil o reutilizada sigue siendo más fácil de adivinar. Usa una larga y única. Una copia manipulada del programa podría recoger lo que escribas al usarla, así que introduce tus credenciales solo en una versión de confianza.",
                "The password prompt only collects what you type. When protecting audio, HideWave uses Argon2id to derive an encryption key from your password, a random value stored in the audio and the contents of any key files you used. The audio contains the encrypted filenames and file contents. The password and encryption key are kept out of the audio.\n\nChanging the code to skip the prompt or ignore an error does not produce the correct key. With a different key, the cryptographic check fails and HideWave cannot return the original files. The source code shows how to derive the key and run that check. You supply the secrets required to do it.\n\nArgon2id makes each password guess costly, but a weak or reused password is still easier to guess. Use a long, unique password. A tampered copy of the app could record what you type into it, so enter your credentials only in a version you trust.",
            ),
        ),
        (
            "lost-credentials",
            lang.text("¿Qué pasa si olvido la contraseña o pierdo una llave?", "What if I forget the password or lose a key file?"),
            lang.text(
                "HideWave no puede restablecer la contraseña de un audio ya guardado. Para recuperar su contenido necesitas la contraseña original y, si añadiste archivos llave, una copia intacta de cada uno.",
                "HideWave cannot reset the password for audio you have already saved. To recover its contents, you need the original password and a byte-for-byte copy of each key file you added.",
            ),
        ),
        (
            "capacity",
            lang.text("¿Por qué cambia el espacio de un audio a otro?", "Why does capacity vary between audio files?"),
            lang.text(
                "HideWave oculta datos en las muestras que forman la onda de audio una vez descomprimida. Por eso, la duración, el número de canales y la frecuencia de muestreo influyen en cuánto puedes guardar. Dos archivos con tamaños distintos en disco pueden ofrecer la misma capacidad si, al decodificarlos, tienen el mismo número de muestras y usas el mismo ajuste de calidad.\n\nEl espacio que queda para tus archivos también depende de cuántos agregues, de sus nombres y de los datos que HideWave guarda para verificar su integridad.",
                "HideWave hides data in the samples that make up the decoded audio waveform. That is why duration, channel count and sample rate affect how much you can store. Files of different sizes on disk can offer the same capacity if they decode to the same number of samples and you use the same quality setting.\n\nThe space left for your files also depends on how many you add, their filenames and the data HideWave stores to check their integrity.",
            ),
        ),
    ];
    for (id, question, answer) in items {
        question_header(ui, id, question)
            .default_open(id == "password")
            .show(ui, |ui| {
                ui.label(answer);
            });
    }

    question_header(ui, "quality", lang.text(
        "¿Qué cambia entre calidad Alta, Media y Baja?",
        "What changes between High, Medium and Low quality?",
    ))
    .show(ui, |ui| {
        ui.label(lang.text(
            "El ajuste de calidad decide cuánto puede modificar HideWave cada muestra para alojar los datos ocultos. Si quieres conservar el sonido lo más parecido posible al original, elige Alta. Media ofrece más espacio con cambios moderados. Baja da la mayor capacidad, a cambio de cambios que pueden oírse con más facilidad. Los archivos que recuperes conservan sus bytes originales en los tres modos.",
            "The quality setting controls how much HideWave can change each sample to make room for hidden data. Choose High to keep the sound as close as possible to the original. Medium offers more space with a moderate change to the samples. Low gives you the most room, with changes that may be easier to hear. The files you recover retain their original bytes in all three modes.",
        ));
        egui::Grid::new("help-audio-quality")
            .num_columns(3)
            .spacing([15.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                for title in [
                    lang.text("Calidad", "Quality"),
                    lang.text("Bits por muestra", "Bits per sample"),
                    lang.text("Capacidad bruta", "Gross capacity"),
                ] {
                    ui.strong(title);
                }
                ui.end_row();
                for quality in Quality::ALL {
                    let ratio = 100.0 / quality.stride() as f64;
                    let percent = format!("{ratio} %");
                    ui.label(quality_name(quality, lang));
                    ui.label((16 / quality.stride()).to_string());
                    ui.label(lang.text(percent.replace('.', ","), percent));
                    ui.end_row();
                }
            });
        ui.weak(lang.text(
            "La capacidad bruta es el porcentaje del audio PCM que puede alojar datos antes de descontar la cabecera y los demás datos del archivo protegido.",
            "Gross capacity is the percentage of the PCM audio available for hidden data before accounting for the header and other archive data.",
        ));
    });

    for (id, question, answer) in [
        (
            "encryption",
            lang.text("¿Qué cifrado elijo, AES-256-GCM o ChaCha20-Poly1305?", "Which encryption should I choose, AES-256-GCM or ChaCha20-Poly1305?"),
            lang.text(
                "Los dos cifrados protegen los nombres y el contenido de los archivos. También verifican que se esté usando la clave correcta y que los datos protegidos sigan intactos. En ambos casos, HideWave deriva la clave con Argon2id a partir de la contraseña y de los archivos llave que hayas agregado.\n\nAES-256-GCM es la opción predeterminada. Usa AES para cifrar y GCM para verificar la integridad. ChaCha20-Poly1305 ofrece otra forma de hacer lo mismo, con ChaCha20 para cifrar y Poly1305 para verificar. Puedes dejar AES-256-GCM para el uso habitual o elegir ChaCha20-Poly1305 si prefieres ese algoritmo. HideWave detecta lo que usaste al abrir el audio. La calidad del portador y el formato de salida se eligen por separado.",
                "Both options protect filenames and file contents. They also check that the correct key is in use and that the protected data is intact. In both cases, HideWave derives the key with Argon2id from your password and any key files you added.\n\nAES-256-GCM is the default. It uses AES to encrypt data and GCM to check integrity. ChaCha20-Poly1305 uses a different pair for the same tasks, ChaCha20 for encryption and Poly1305 for verification. You can keep AES-256-GCM for everyday use or choose ChaCha20-Poly1305 if you prefer that algorithm. HideWave detects what you used when it opens the audio. Carrier quality and output format are separate choices.",
            ),
        ),
        (
            "formats",
            lang.text("¿Por qué puedo abrir un MP3, pero no guardarlo como MP3?", "Why can I open an MP3 but not save as MP3?"),
            lang.text(
                "Al abrir un MP3, HideWave lo decodifica y trabaja sobre las muestras de audio resultantes. En esas muestras se insertan los datos ocultos y se guarda un archivo protegido aparte. El MP3 de entrada se conserva.\n\nSi guardáramos el resultado como MP3, el codificador volvería a comprimirlo con pérdida y podría alterar las pequeñas diferencias entre muestras donde están guardados los datos. Un audio puede sonar casi igual tras esa conversión y aun así haber perdido los archivos ocultos.\n\nPor eso HideWave ofrece WAV, FLAC y APE como salida. Los tres permiten conservar las muestras del audio protegido. FLAC es la opción predeterminada y comprime sin pérdida. Al compartirlo, envía el archivo tal como se guardó para evitar que un servicio lo recodifique.",
                "When you open an MP3, HideWave decodes it and works with the resulting audio samples. It inserts the hidden data into those samples and then saves a separate protected file. The input MP3 is kept as it was.\n\nSaving the result as MP3 would run it through lossy compression again. That could change the small differences between samples where the hidden data lives. Audio can sound almost identical after that conversion even if the hidden files are lost.\n\nHideWave offers WAV, FLAC and APE as output formats because all three can preserve the protected audio samples. FLAC is the default and uses lossless compression. When sharing the result, send the file as saved so a service does not transcode it.",
            ),
        ),
        (
            "key-files",
            lang.text("¿Para qué sirven los archivos llave?", "What are key files for?"),
            lang.text(
                "Los archivos llave son una protección adicional que eliges al guardar. Si los usaste, la recuperación requiere también el contenido exacto de cada uno. El nombre y la extensión pueden cambiar, y una copia intacta funciona igual. Puedes generarlos en Seguridad y exportación y guardarlos por separado del audio protegido.",
                "Key files are an extra layer you can choose when saving. If you used them, recovery also needs the exact contents of each one. You can change their names and extensions, and an intact copy works just as well. Generate key files under Security and export and keep them separate from the protected audio.",
            ),
        ),
    ] {
        question_header(ui, id, question).show(ui, |ui| { ui.label(answer); });
    }
}

fn question_header(ui: &Ui, id: &str, question: &str) -> egui::CollapsingHeader {
    egui::CollapsingHeader::new(RichText::new(question).strong()).id_salt(ui.id().with(id))
}
