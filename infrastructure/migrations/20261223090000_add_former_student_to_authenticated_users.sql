-- Decision of an administrator that the user is no longer a student
ALTER TABLE authenticated_users ADD COLUMN former_student BOOLEAN NOT NULL DEFAULT FALSE;
