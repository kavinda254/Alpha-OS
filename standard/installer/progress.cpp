// Qt 6 plugin for the pinned Calamares 3.3.14 (amd64) execution view.
#include <QApplication>
#include <QFile>
#include <QLabel>
#include <QProgressBar>
#include <QQmlExtensionPlugin>
#include <QQmlEngine>
#include <dlfcn.h>

class Bridge : public QObject {
    Q_OBJECT
    Q_PROPERTY(double fraction READ fraction NOTIFY changed)
    Q_PROPERTY(QString task READ task NOTIFY changed)
    Q_PROPERTY(int theme READ theme NOTIFY themeChanged)
    double progress = 0;
    QString message;
public:
    double fraction() const { return progress; }
    QString task() const { return message; }
    int theme() const { return qApp->property("alphaTheme").toInt(); }
    Q_INVOKABLE void nextTheme() {
        int i = (theme()+1)%5;
        QFile style(QString("/etc/calamares/branding/alpha/theme%1.qss").arg(i));
        if (!style.open(QIODevice::ReadOnly)) return;
        const QString css = QString::fromUtf8(style.readAll());
        qApp->setProperty("alphaTheme", i);
        for (auto *window : QApplication::topLevelWidgets())
            if (window->findChild<QWidget*>("slideshow") || window->inherits("QMainWindow"))
                window->setStyleSheet(css);
        emit themeChanged();
    }
    Q_INVOKABLE void attach() {
        // Resolve the existing JobQueue singleton. Do not create a second queue.
        auto instance = reinterpret_cast<QObject*(*)()>(
            dlsym(RTLD_DEFAULT, "_ZN9Calamares8JobQueue8instanceEv"));
        QObject *queue = instance ? instance() : nullptr;
        if (!queue || !connect(queue, SIGNAL(progress(double,QString)), this,
                              SLOT(updateJob(double,QString)), Qt::QueuedConnection)) {
            qWarning("ALPHA: no job signal, keeping native progress controls");
            return;
        }
        for (auto *w : QApplication::allWidgets()) {
            if (w->objectName() == "exec-progress" || w->objectName() == "exec-message")
                w->hide();
        }
        qInfo("ALPHA: connected to Calamares JobQueue");
    }
public slots:
    void updateJob(double percent, const QString &description) {
        progress = qBound(0.0, percent, 1.0);
        if (!description.isEmpty()) message = description;
        emit changed();
    }
signals:
    void changed();
    void themeChanged();
};

class ProgressPlugin : public QQmlExtensionPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QQmlExtensionInterface_iid)
public:
    void registerTypes(const char *uri) override {
        qmlRegisterType<Bridge>(uri, 1, 0, "JobProgress");
    }
};
#include "progress.moc"
