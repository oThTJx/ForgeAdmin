// Jenkins (commonly wired to Gitee webhooks). Delegates to scripts/ci.sh so the
// gate is identical to Gitee Go / GitHub Actions.
pipeline {
    agent any
    options {
        timestamps()
        buildDiscarder(logRotator(numToKeepStr: '20'))
        timeout(time: 45, unit: 'MINUTES')
    }
    triggers {
        // Wire the Gitee webhook in the job config; polling is a fallback.
        pollSCM('H/15 * * * *')
    }
    stages {
        stage('Gates') {
            steps {
                sh 'bash scripts/ci.sh'
            }
        }
    }
    post {
        always {
            deleteDir()
        }
    }
}
