#include "hearth-reader/awake.h"

#include <QtCore/QLoggingCategory>
#include <QtDBus/QDBusConnection>
#include <QtDBus/QDBusMessage>
#include <QtDBus/QDBusPendingCallWatcher>
#include <QtDBus/QDBusPendingReply>

namespace hearth::reader {

namespace {

Q_LOGGING_CATEGORY(lcAwake, "hearth.reader.awake")

// https://specifications.freedesktop.org/idle-inhibit-spec/latest/
QDBusMessage call(const QString &method)
{
    const QString name = QStringLiteral("org.freedesktop.ScreenSaver");
    QDBusMessage call = QDBusMessage::createMethodCall(
        name, QStringLiteral("/org/freedesktop/ScreenSaver"), name, method);
    call.setAutoStartService(false);
    return call;
}

void letGo(std::uint32_t cookie)
{
    QDBusConnection::sessionBus().send(call(QStringLiteral("UnInhibit")) << cookie);
}

} // namespace

void Awake::keep(bool wanted)
{
    if (wanted == m_wanted) {
        return;
    }
    m_wanted = wanted;
    if (wanted) {
        hold();
    } else if (m_cookie) {
        letGo(*m_cookie);
        m_cookie.reset();
    }
}

void Awake::hold()
{
    const QDBusMessage inhibit = call(QStringLiteral("Inhibit"))
        << QStringLiteral("Hearth Reader") << QStringLiteral("Reading");
    auto *answer =
        new QDBusPendingCallWatcher(QDBusConnection::sessionBus().asyncCall(inhibit), this);
    connect(answer, &QDBusPendingCallWatcher::finished, this, [this, answer] {
        answer->deleteLater();
        const QDBusPendingReply<std::uint32_t> cookie = *answer;
        if (cookie.isError()) {
            qCInfo(lcAwake) << "the screen may turn off:" << cookie.error().message();
            return;
        }
        // The book may be closed by now, or closed and opened again.
        if (m_wanted && !m_cookie) {
            m_cookie = cookie.value();
        } else {
            letGo(cookie.value());
        }
    });
}

} // namespace hearth::reader
