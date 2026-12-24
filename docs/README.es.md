[English](../README.md) | [Русский](README.ru.md) | [Español](README.es.md) | [Deutsch](README.de.md)

# Stolz · Tablero de equipo

**Planifica tus tareas y termínalas a tiempo.**

Stolz es un tablero kanban de escritorio para equipos. Su nombre alude a Andréi Stolz, personaje de la novela *Oblómov* de Iván Goncharov. Su iniciativa contrasta con la inercia de Oblómov e inspira el propósito de la aplicación.

Todo el equipo abre el mismo tablero desde una carpeta compartida. La interfaz está disponible en español, inglés, ruso y alemán. La versión ya compilada funciona sin instalar Rust.

## Instalación y primer inicio

Compila la aplicación siguiendo las instrucciones de abajo y coloca el ejecutable en una carpeta SMB compartida. En Windows necesitas un controlador de OpenGL que funcione. En Linux necesitas X11 o XWayland, OpenGL y un sistema de archivos que admita bloqueos entre equipos y enlaces duros.

1. El líder del equipo abre primero la aplicación, introduce su nombre y elige un acceso secreto. **Generar** crea un acceso aleatorio. Guárdalo antes de continuar. La aplicación crea un archivo cifrado `users.txt` junto al ejecutable.
2. Si falta `users.txt` y aún quedan datos de un tablero anterior en la carpeta compartida, la configuración pide confirmación antes de borrar las tarjetas y los comentarios antiguos. Si el archivo de usuarios está dañado o no puede leerse, aparece un error.
3. El líder abre **Usuarios**, añade a cada participante, elige su rol y le asigna un acceso secreto único que debe comunicarle. Desde esa misma ventana se puede cambiar el nombre, el rol o el acceso, así como eliminar una cuenta. Si se cambia el acceso, el usuario debe iniciar sesión con el nuevo valor.
4. Los participantes ejecutan la aplicación desde la misma carpeta e introducen el acceso que recibieron. No hay una contraseña aparte. El tablero y la lista de usuarios se actualizan aproximadamente cada cuatro segundos. **Actualizar** solicita una actualización inmediata.

La aplicación aplica Argon2id con sal a los accesos secretos y cifra los nombres y roles con XChaCha20-Poly1305. Los accesos guardados no se pueden consultar en la aplicación. Si un participante pierde el suyo, el líder le asigna uno nuevo. Para recuperar el acceso de un líder se necesita su código secreto u otro líder con acceso vigente.

Configura los permisos de la carpeta compartida. El líder necesita permiso para crear y reemplazar `users.txt` en la raíz de la carpeta. Los demás participantes necesitan acceso de lectura a `users.txt` y de lectura y escritura a `kanban.lock`. Da a los participantes permiso de escritura en `board-data/` y reserva al líder la modificación y el borrado del archivo de usuarios. Durante la configuración inicial, el líder también necesita permiso para crear `board-data/` y eliminar el registro anterior si restablece el tablero.

### Actualización desde una versión anterior

Cierra la aplicación anterior en todos los equipos, guarda una copia de seguridad de `users.txt` y `board-data/` y reemplaza el ejecutable. Si la nueva versión encuentra un `users.txt` antiguo en texto plano, pide configurar un acceso secreto para el líder. Si el nombre coincide exactamente con el de un único líder anterior, se conserva su cuenta. Se conservan las tarjetas, los comentarios y las asignaciones. Después de configurar el tablero, asigna nuevos accesos secretos a los participantes anteriores en **Usuarios**.

## Ajustes de la interfaz

El botón con el engranaje abre los ajustes desde la pantalla de inicio de sesión y desde el tablero. Puedes elegir el tema Claro, Oscuro, Dracula Edition o Alucard Edition y cambiar el idioma. Están disponibles el español, el inglés, el ruso y el alemán. Los cambios se aplican de inmediato y se guardan en el perfil del usuario del equipo. En la parte inferior se muestran el autor, el enlace a GitHub, la versión y la licencia.

## Trabajo con tareas

| Acción | Líder de equipo | Asistente de equipo | Desarrollador |
| --- | --- | --- | --- |
| Crear una tarjeta | Sí | | |
| Asignar una tarjeta | A cualquier participante | Asignar a un desarrollador una idea sin responsable o transferir una tarjeta entre desarrolladores | |
| Mover una tarjeta entre columnas de trabajo contiguas | Sí | Sí | Solo las propias |
| Completar una tarea en revisión o devolverla a revisión | Sí | Sí | |
| Añadir un comentario | Sí | Sí | Sí |
| Archivar, restaurar o eliminar ideas o tareas terminadas | Sí | Sí | |

Actualiza todos los clientes a la versión 1.1 antes de usar estas acciones. Las versiones anteriores no pueden leer los nuevos eventos. Al restaurar una tarjeta vuelve a su columna original con todos sus datos. La eliminación requiere confirmación y conserva el historial.

Las columnas siguen el orden **Ideas → Asignada → En curso → En revisión → Completada**. Una tarjeta que se crea sin responsable empieza en **Ideas**. La primera asignación la mueve a **Asignada**. Para mover una tarjeta, usa los botones de la tarjeta o arrástrala a una columna contigua. Haz clic en una tarjeta para abrirla. El título y la descripción se fijan al crearla, y los comentarios sirven para añadir detalles. La búsqueda abarca el número, el título, la descripción y el responsable. **Mis tareas** muestra las tarjetas asignadas al usuario actual.

### Tareas en la versión 1.2

Actualiza todos los equipos a la versión 1.2 antes de bloquear tareas o añadir listas de control. El historial recupera los cambios anteriores del registro, con los más recientes primero.

Combina la búsqueda y los filtros de responsable y bloqueo con los plazos de las tareas abiertas. La semana va de lunes a domingo. La búsqueda incluye los pasos y el motivo del bloqueo.

El líder, su asistente y la persona asignada pueden bloquear una tarea abierta indicando el motivo, desbloquearla y gestionar su lista de control. Las tarjetas bloqueadas permanecen en su columna. El tablero muestra el progreso. En ajustes, «Reducir movimiento» desactiva la nieve animada, las transiciones y el movimiento del botón de acceso.

## Calendario y recordatorios

El líder puede indicar una fecha límite en formato `DD/MM/AAAA` al crear una tarea o cambiarla en su tarjeta. Las tareas con fecha límite aparecen en el calendario. **Próximos eventos**, junto al logotipo, muestra las fechas límite de tus tareas pendientes y tus recordatorios personales o compartidos aún sin marcar. Los eventos de hoy tienen un fondo rojo claro. Desplázate por la lista para ver más y pulsa un evento para abrir la tarjeta o su día en el calendario.

Para crear un recordatorio, abre **Calendario**, elige un día e introduce una hora local y un texto. El líder y su asistente pueden elegir un destinatario o crear un recordatorio para todos. Los desarrolladores pueden crearlos para sí mismos. Cada usuario ve sus propios recordatorios y los compartidos. Cuando llega la hora, el recordatorio aparece en el tablero. **Listo** lo marca solo para el usuario actual. El destinatario puede borrar un recordatorio personal, y el creador puede borrar uno compartido.

Actualiza la aplicación de todos los participantes antes de usar el calendario en un tablero compartido. Esta versión lee las entradas del registro de fechas límite y recordatorios.

## Colaboración y copias de seguridad

`board-data/` contiene el registro del tablero. Cada cambio de una tarjeta o un recordatorio se publica en un archivo JSON separado. Antes de escribir, la aplicación adquiere un bloqueo de archivo, lee las entradas nuevas y vuelve a comprobar los permisos y el estado de los datos. Si otro participante ya ha cambiado una tarjeta, la interfaz avisa del conflicto. Abre la tarjeta actualizada y vuelve a intentarlo. Los comentarios se guardan independientemente de otros cambios en la tarjeta.

Usa una carpeta SMB activa con bloqueos de archivos operativos. Las copias sin conexión y las carpetas sincronizadas mediante servicios externos mantienen copias independientes del registro. Para hacer una copia de seguridad, guarda `users.txt` y todo `board-data/` después de que todos cierren la aplicación, o crea una instantánea en el servidor de archivos. El servidor debe estar accesible durante la escritura.

El acceso secreto permite actuar como su titular. Los participantes con permiso de escritura directo en `board-data/` pueden modificar o borrar el registro manualmente. Gestiona los permisos de la carpeta compartida en Windows o en el servidor de archivos.

Las pruebas en un sistema de archivos local cubren permisos de rol, reconstrucción del tablero, cambios en conflicto y escritura concurrente de 64 comentarios desde cuatro procesos. Para verificar tu recurso SMB, ejecuta la aplicación en dos equipos distintos, añade comentarios a la misma tarjeta al mismo tiempo y comprueba que se ven ambos al actualizar.

## Compilación desde el código fuente

Instala Rust 1.89 o posterior y ejecuta estos comandos desde la raíz del repositorio.

```sh
cargo build --release --locked
cargo test --locked
```

El ejecutable aparece en `target/release` con el nombre `kanban-board` en Linux o `kanban-board.exe` en Windows. Cópialo a la carpeta compartida para instalar la aplicación. Busca `users.txt` y `board-data/` junto al ejecutable.

Para probar la compilación de Linux desde la raíz del repositorio, ejecuta este comando.

```sh
./target/release/kanban-board
```

En Windows, ejecuta `target\release\kanban-board.exe`. Si todavía no hay un archivo de usuarios junto al ejecutable, sigue los pasos de la configuración inicial.

Tras la primera descarga de dependencias, puedes compilar con `--offline`. La aplicación trabaja con archivos de la carpeta compartida y no se conecta a servicios externos.

## Estructura del repositorio

- `src/` contiene el código de la aplicación y las pruebas.
- `Cargo.toml` y `Cargo.lock` definen la compilación y fijan las dependencias.
- `third-party/` contiene los avisos y las licencias de los componentes de terceros.

Git ignora `users.txt`, los archivos de trabajo y los registros de la carpeta compartida, el directorio de compilación `target/` y los ejecutables `Kanban.exe` y `kanban-linux` de la raíz del repositorio.

## Licencia

Stolz Kanban se distribuye bajo la licencia [GNU Affero General Public License v3.0](../LICENSE) (`AGPL-3.0-only`).
